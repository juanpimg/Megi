#!/usr/bin/env rust
//! Scriptable probe for the Megi engine: load, inspect and drive a WebView from stdin.
//!
//! Usage: `cargo run -p megi-webview --features full --bin megi-probe`
//! Then send one command per line (`help` lists them). Every command prints
//! observable engine state so a slow or broken page can be localized precisely.

use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::time::{Duration, Instant};

use megi_core::NodeId;
use megi_render::evaluate_on_document;
use megi_webview::{ClickOutcome, NavigationMark, WebEvent, WebView, WebViewOptions};

#[derive(Debug, Clone, PartialEq)]
enum Command {
    Load(String),
    Viewport(String),
    Full,
    Dump,
    Dom(usize),
    Links,
    Hit(f32, f32),
    Click(f32, f32),
    Type(String),
    Key(String),
    Wheel(f32, f32),
    Eval(String),
    Shot(String),
    Wait(u64),
    Help,
    Quit,
}

fn parse_line(line: &str) -> Result<Command, String> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(Command::Help);
    }
    let (verb, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    match verb {
        "load" | "viewport" if rest.is_empty() => Err(format!("{verb} needs a URL")),
        "load" => Ok(Command::Load(rest.to_owned())),
        "viewport" => Ok(Command::Viewport(rest.to_owned())),
        "full" => Ok(Command::Full),
        "dump" => Ok(Command::Dump),
        "dom" => Ok(Command::Dom(rest.parse().unwrap_or(3))),
        "links" => Ok(Command::Links),
        "hit" | "click" => {
            let mut parts = rest.split_whitespace();
            let x = parts
                .next()
                .ok_or("missing x")?
                .parse::<f32>()
                .map_err(|error| error.to_string())?;
            let y = parts
                .next()
                .ok_or("missing y")?
                .parse::<f32>()
                .map_err(|error| error.to_string())?;
            if verb == "hit" {
                Ok(Command::Hit(x, y))
            } else {
                Ok(Command::Click(x, y))
            }
        }
        "type" if rest.is_empty() => Err("type needs text".to_owned()),
        "type" => Ok(Command::Type(rest.to_owned())),
        "key" if rest.is_empty() => Err("key needs a key name".to_owned()),
        "key" => Ok(Command::Key(rest.to_owned())),
        "wheel" => {
            let mut parts = rest.split_whitespace();
            let dx = parts
                .next()
                .ok_or("missing dx")?
                .parse::<f32>()
                .map_err(|error| error.to_string())?;
            let dy = parts
                .next()
                .ok_or("missing dy")?
                .parse::<f32>()
                .map_err(|error| error.to_string())?;
            Ok(Command::Wheel(dx, dy))
        }
        "eval" if rest.is_empty() => Err("eval needs an expression".to_owned()),
        "eval" => Ok(Command::Eval(rest.to_owned())),
        "shot" if rest.is_empty() => Err("shot needs a path".to_owned()),
        "shot" => Ok(Command::Shot(rest.to_owned())),
        "wait" => Ok(Command::Wait(rest.parse().unwrap_or(1))),
        "quit" | "exit" => Ok(Command::Quit),
        "help" | "?" => Ok(Command::Help),
        other => Err(format!("unknown command: {other}")),
    }
}

const HELP: &str = "commands: load URL | viewport URL | full | dump | dom [depth] | links | \
hit X Y | click X Y | type TEXT | key KEY | wheel DX DY | eval EXPR | shot PATH | \
wait SECS | help | quit
note: eval binds a fresh realm to the current DOM; page-local JS variables are not retained,
but DOM, computed styles and document.url are live. Every load prints the navigation timeline,
RenderStats, console entries, network events and body text.";

fn print_dump(web: &WebView) {
    if let Some(timeline) = web.timeline() {
        for (name, mark) in [
            ("requested", NavigationMark::Requested),
            ("document_ready", NavigationMark::DocumentReady),
            ("first_frame", NavigationMark::FirstFrame),
            ("full_page", NavigationMark::FullPageReady),
        ] {
            if let Some(at) = timeline.at(mark) {
                println!("timeline.{name}_ms={:.1}", at.as_secs_f64() * 1000.0);
            }
        }
        println!(
            "timeline.total_ms={:.1}",
            timeline.total().as_secs_f64() * 1000.0
        );
    }
    web.with_frame(|frame| {
        println!("url={}", frame.url);
        println!(
            "content={}x{} full_page={}",
            frame.content_width, frame.content_height, frame.full_page
        );
        println!(
            "hit_regions={} video_tracks={}",
            frame.hit_regions.len(),
            frame.video_tracks.len()
        );
        let timings = &frame.stats.timings;
        for (name, value) in [
            ("fetch", timings.fetch),
            ("styles", timings.styles),
            ("fonts", timings.fonts),
            ("scripting", timings.scripting),
            ("event_loop", timings.event_loop),
            ("layout", timings.layout),
            ("paint", timings.paint),
            ("raster", timings.raster),
            ("total", timings.total),
        ] {
            println!("timing.{name}_ms={:.1}", value.as_secs_f64() * 1000.0);
        }
        println!(
            "scripts executed={} skipped={} failed={} bytes={}",
            frame.stats.scripts_executed,
            frame.stats.scripts_skipped,
            frame.stats.scripts_failed,
            frame.stats.script_bytes
        );
        println!(
            "console_errors={} warnings={} network_events={}",
            frame.stats.console_errors,
            frame.stats.warnings.len(),
            frame.stats.network.len()
        );
        for warning in &frame.stats.warnings {
            println!("warning={warning}");
        }
        for entry in frame.stats.console.iter().take(20) {
            println!(
                "console.{}: {}",
                entry.level,
                entry.message.chars().take(300).collect::<String>()
            );
        }
        for event in frame.stats.network.iter().take(20) {
            println!("network={event:?}");
        }
        let mut text = String::new();
        collect_text(&frame.document, frame.document.root(), &mut text, 240);
        println!("body_text={text}");
    });
}

fn collect_text(doc: &megi_core::Document, node: NodeId, out: &mut String, limit: usize) {
    if out.chars().count() >= limit {
        return;
    }
    let node_ref = doc.try_node(node).expect("node belongs to document");
    if let Some(text) = node_ref.as_text() {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            out.push_str(trimmed);
            out.push(' ');
        }
    }
    let mut child = node_ref.first_child;
    while let Some(id) = child {
        collect_text(doc, id, out, limit);
        child = doc.try_node(id).and_then(|n| n.next_sibling);
    }
}

fn print_dom(web: &WebView, max_depth: usize) {
    web.with_frame(|frame| {
        print_node(&frame.document, frame.document.root(), 0, max_depth);
    });
}

fn print_node(doc: &megi_core::Document, id: NodeId, depth: usize, max_depth: usize) {
    if depth > max_depth {
        return;
    }
    let Some(node) = doc.try_node(id) else {
        return;
    };
    let label = match node.as_element() {
        Some(el) => {
            let id_attr = el
                .attributes
                .iter()
                .find(|a| a.local_name == "id")
                .map_or_else(String::new, |a| a.value_str());
            let class = el
                .attributes
                .iter()
                .find(|a| a.local_name == "class")
                .map_or_else(String::new, |a| a.value_str());
            format!("<{} id={id_attr} class={class}>", el.local_name)
        }
        None => format!("{:?}", node.kind),
    };
    let label: String = label.chars().take(120).collect();
    println!("{}{label}", "  ".repeat(depth));
    let mut child = node.first_child;
    while let Some(next) = child {
        print_node(doc, next, depth + 1, max_depth);
        child = doc.try_node(next).and_then(|n| n.next_sibling);
    }
}

fn run() -> Result<(), String> {
    let mut options = WebViewOptions::new(1280, 800).map_err(|error| error.to_string())?;
    options.full_page = false;
    let mut web = WebView::new(options).map_err(|error| error.to_string())?;
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|error| error.to_string())?;
        print!("probe> ",);
        let _ = out.flush();
        let command = match parse_line(&line) {
            Ok(command) => command,
            Err(error) => {
                println!("error={error}");
                continue;
            }
        };
        match command {
            Command::Load(url) | Command::Viewport(url) => {
                let started = Instant::now();
                match web.load_viewport(&url) {
                    Ok(_) => println!(
                        "load=ok wall_ms={:.1}",
                        started.elapsed().as_secs_f64() * 1000.0
                    ),
                    Err(error) => println!("load=error {error}"),
                }
                print_dump(&web);
            }
            Command::Full => {
                let started = Instant::now();
                match web.render_full_page() {
                    Ok(_) => println!(
                        "full=ok wall_ms={:.1}",
                        started.elapsed().as_secs_f64() * 1000.0
                    ),
                    Err(error) => println!("full=error {error}"),
                }
                print_dump(&web);
            }
            Command::Dump => print_dump(&web),
            Command::Dom(depth) => print_dom(&web, depth),
            Command::Links => {
                web.with_frame(|frame| {
                    for (index, region) in frame.hit_regions.iter().enumerate() {
                        println!("region[{index}] {:?} kind={:?}", region.rect, region.kind);
                    }
                });
            }
            Command::Hit(x, y) => {
                let link = web.link_at(x, y).map(|l| l.href).unwrap_or_default();
                let node = web
                    .hit_test(x, y)
                    .map(|n| format!("{n:?}"))
                    .unwrap_or_default();
                println!("hit=({x},{y}) node={node} link={link}");
            }
            Command::Click(x, y) => match web.click_at(x, y) {
                Ok(ClickOutcome::NavigateLink(url)) => {
                    println!("click=NavigateLink({url})");
                    let started = Instant::now();
                    match web.load_viewport(&url) {
                        Ok(_) => println!(
                            "navigated=ok wall_ms={:.1}",
                            started.elapsed().as_secs_f64() * 1000.0
                        ),
                        Err(error) => println!("navigated=error {error}"),
                    }
                    print_dump(&web);
                }
                Ok(outcome) => println!("click={outcome:?}"),
                Err(error) => println!("click=error {error}"),
            },
            Command::Type(text) => match web.type_text(&text) {
                Ok(true) => println!("type=ok"),
                Ok(false) => println!("type=ignored"),
                Err(error) => println!("type=error {error}"),
            },
            Command::Key(key) => {
                let code = format!("Key{}", key.to_uppercase().chars().next().unwrap_or('?'));
                match web.key_down(&key, &code, false, false, false, false) {
                    Ok(outcome) => println!("key={outcome:?}"),
                    Err(error) => println!("key=error {error}"),
                }
            }
            Command::Wheel(dx, dy) => {
                web.enqueue_event(WebEvent::Wheel { dx, dy });
                println!("wheel=queued");
            }
            Command::Eval(source) => {
                let Some(mut doc) = web.with_frame(|frame| frame.document.clone()) else {
                    println!("eval=no-frame");
                    continue;
                };
                let url = web
                    .with_frame(|frame| frame.url.clone())
                    .unwrap_or_default();
                match evaluate_on_document(&mut doc, &HashMap::new(), &source, &url) {
                    Ok(value) => println!("eval={value}"),
                    Err(error) => println!("eval=error {error}"),
                }
            }
            Command::Shot(path) => match web.with_frame(|frame| frame.png.clone()) {
                Some(png) => match std::fs::write(&path, png) {
                    Ok(()) => println!("shot={path}"),
                    Err(error) => println!("shot=error {error}"),
                },
                None => println!("shot=no-frame"),
            },
            Command::Wait(secs) => {
                std::thread::sleep(Duration::from_secs(secs.min(60)));
                println!("wait={secs}s");
            }
            Command::Help => println!("{HELP}"),
            Command::Quit => break,
        }
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("megi-probe: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_navigation_interaction_and_inspection_commands() {
        assert_eq!(
            parse_line("load https://example.org/").unwrap(),
            Command::Load("https://example.org/".to_owned())
        );
        assert_eq!(
            parse_line("  click 12.5 40 ").unwrap(),
            Command::Click(12.5, 40.0)
        );
        assert_eq!(parse_line("dom 5").unwrap(), Command::Dom(5));
        assert_eq!(
            parse_line("eval window.title").unwrap(),
            Command::Eval("window.title".to_owned())
        );
        assert!(parse_line("load").is_err());
        assert_eq!(parse_line("bogus").unwrap_err(), "unknown command: bogus");
    }
}
