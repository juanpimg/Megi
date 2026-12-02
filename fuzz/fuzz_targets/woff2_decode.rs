#![no_main]

use libfuzzer_sys::fuzz_target;

const MAX_SFNT_BYTES: usize = 64 * 1024 * 1024;

fuzz_target!(|data: &[u8]| {
    
    if data.len() > 256 * 1024 {
        return;
    }
    if let Ok(sfnt) = megi_fonts::decode_web_font(data) {
        assert!(
            sfnt.len() <= MAX_SFNT_BYTES,
            "decoded sfnt exceeds the cap: {} bytes",
            sfnt.len()
        );
    }
});
