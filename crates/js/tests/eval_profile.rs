//! Offline profile of one `eval`: parse, compile and execute measured apart.
//!
//! Boa has no JIT, so a multi-megabyte bundle costs whatever its parse plus its execution cost;
//! these numbers say which half to attack. Run with:
//! `MEGI_PROFILE_FILE=/path/bundle.js cargo test -p megi-js --release --test eval_profile -- --ignored --nocapture`

use boa_engine::{Context, Source};
use std::time::Instant;

#[test]
#[ignore = "needs MEGI_PROFILE_FILE"]
fn profile_one_bundle() {
    let path = std::env::var("MEGI_PROFILE_FILE").expect("MEGI_PROFILE_FILE");
    let text = std::fs::read_to_string(&path).expect("read bundle");
    let mut context = Context::default();
    let started = Instant::now();
    let source = Source::from_bytes(text.as_bytes());
    let script = boa_engine::Script::parse(source, None, &mut context).expect("parse");
    let parsed = started.elapsed();
    let started = Instant::now();
    let _ = script.evaluate(&mut context);
    let evaluated = started.elapsed();
    println!(
        "profile: {} bytes, parse {} ms, evaluate {} ms, total {} ms",
        text.len(),
        parsed.as_millis(),
        evaluated.as_millis(),
        (parsed + evaluated).as_millis()
    );
}
