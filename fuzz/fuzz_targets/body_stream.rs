#![no_main]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use libfuzzer_sys::fuzz_target;

const MAX_FUZZ_INPUT: usize = 128 * 1024;

const MAX_CHUNKS: usize = 32;
const MAX_PULLS: usize = 96;

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_FUZZ_INPUT {
        return;
    }

    
    let bytes = megi_net::RequestBody::bytes(data);
    if bytes.len() != Some(data.len()) || bytes.is_empty() != data.is_empty() {
        return;
    }
    let _ = format!("{bytes:?}");
    let from_slice = megi_net::RequestBody::from(data);
    if from_slice.len() != Some(data.len()) {
        return;
    }

    
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    let mut cursor = 0usize;
    while cursor < data.len() && chunks.len() < MAX_CHUNKS {
        let length = usize::from(data[cursor]).min(255);
        cursor += 1;
        let end = (cursor + length).min(data.len());
        chunks.push(data[cursor..end].to_vec());
        cursor = end;
    }

    
    let mode = usize::from(data.first().copied().unwrap_or(0)) % 4;
    let index = Arc::new(AtomicUsize::new(0));
    let loaded = Arc::new(AtomicUsize::new(0));
    let chunks_for_stream = Arc::new(chunks);
    let mut stream = megi_net::RequestBody::stream({
        let index = Arc::clone(&index);
        let chunks = Arc::clone(&chunks_for_stream);
        move |max: usize| {
            let position = index.fetch_add(1, Ordering::Relaxed);
            if position >= chunks.len() {
                return Ok(None);
            }
            let chunk = chunks[position].clone();
            
            let chunk = megi_fuzz::producer_chunk(&chunk, max, mode);
            Ok(Some(chunk))
        }
    });

    
    let mut pulled = 0usize;
    let mut pulls = 0usize;
    let mut max_bytes = 0usize;
    let mut expected_rejections = 0usize;
    let mut rejected = 0usize;
    while pulls < MAX_PULLS {
        let max = if data.is_empty() {
            0
        } else {
            usize::from(data[pulls % data.len()]).saturating_mul(3)
        };
        let position = index.load(Ordering::Relaxed);
        let oversize_expected = mode == 3 && max > 0 && position < chunks_for_stream.len();
        let pull = match &mut stream {
            megi_net::RequestBody::Stream(producer) => {
                if oversize_expected {
                    expected_rejections += 1;
                }
                megi_fuzz::pull_chunk_checked(&mut **producer, max)
            }
            megi_net::RequestBody::Bytes(bytes) => Ok(Some(std::mem::take(bytes))),
        };
        let chunk = match pull {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(_) => {
                rejected += 1;
                pulls += 1;
                continue;
            }
        };
        pulled = pulled.saturating_add(chunk.len());
        max_bytes = max_bytes.max(chunk.len());
        if pulled > MAX_FUZZ_INPUT {
            break;
        }
        pulls += 1;
    }
    assert_eq!(
        rejected, expected_rejections,
        "oversize producer chunks must be rejected with a typed error"
    );
    loaded.store(pulled.min(MAX_FUZZ_INPUT), Ordering::Relaxed);
    let _ = (loaded, max_bytes);

    
    let mut failing = megi_net::RequestBody::stream({
        move |_max: usize| Err(megi_net::FetchError::RequestBody("fuzz".to_string()))
    });
    if let megi_net::RequestBody::Stream(producer) = &mut failing {
        let _ = producer.next_chunk(16);
    }
});
