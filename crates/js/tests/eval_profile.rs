#![cfg(feature = "js")]

//! Offline profile of one `eval`: parse, compile and execute measured apart.
//!
//! Boa has no JIT, so a multi-megabyte bundle costs whatever its parse plus its execution cost;
//! these numbers say which half to attack. Run with:
//! `MEGI_PROFILE_FILE=/path/bundle.js cargo test -p megi-js --release --test eval_profile -- --ignored --nocapture`
//!
//! `profile_repeated_bundle_with_script_cache` compares two fresh `Script::parse` calls with
//! two `JsRuntime::eval` calls on the same source, i.e. the parse cost before and after the
//! cache. Both tests are ignored because they need a real bundle path.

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

#[test]
#[ignore = "needs MEGI_PROFILE_FILE"]
fn profile_repeated_bundle_with_script_cache() {
    let path = std::env::var("MEGI_PROFILE_FILE").expect("MEGI_PROFILE_FILE");
    let text = std::fs::read_to_string(&path).expect("read bundle");

    // Baseline: the pre-cache path parsed the source on every `eval`. Two fresh
    // Script::parse calls in one Context isolate that repeated parse cost.
    let mut context = Context::default();
    let started = Instant::now();
    let first_raw =
        boa_engine::Script::parse(Source::from_bytes(text.as_bytes()), None, &mut context)
            .expect("first raw parse");
    let raw_first = started.elapsed();
    let started = Instant::now();
    let second_raw =
        boa_engine::Script::parse(Source::from_bytes(text.as_bytes()), None, &mut context)
            .expect("second raw parse");
    let raw_second = started.elapsed();

    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let started = Instant::now();
    runtime.eval(&text, "profile-cache.js").expect("first eval");
    let cached_first = started.elapsed();
    let started = Instant::now();
    runtime
        .eval(&text, "profile-cache.js")
        .expect("second eval");
    let cached_second = started.elapsed();

    println!(
        "profile-repeat: {} bytes, raw_parse_1 {} ms, raw_parse_2 {} ms, cached_eval_1 {} ms, cached_eval_2 {} ms, script_parses {}, script_cache_hits {}, shared_source_hits {}",
        text.len(),
        raw_first.as_millis(),
        raw_second.as_millis(),
        cached_first.as_millis(),
        cached_second.as_millis(),
        runtime.script_parses(),
        runtime.script_cache_hits(),
        runtime.script_source_cache().hits(),
    );
    drop((first_raw, second_raw));
}
