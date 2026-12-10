//! Clean, script-free HTML/CSS builders for YouTube Home, Search, Watch, Shorts,
//! and Channel routes.

use std::fmt::Write;

use megi_net::youtube::{QualityStream, YtChannelPage, YtVideoCard, YtWatchMeta};

/// Escapes untrusted text for safe insertion into HTML body text or double-quoted attributes.
#[must_use]
pub fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Renders the YouTube Home / category feed HTML page.
#[must_use]
pub fn build_home_html(category: Option<&str>, cards: &[YtVideoCard]) -> String {
    let active = category.unwrap_or("all");
    let mut body = String::from(r#"<div class="chips">"#);
    for (slug, label) in [
        ("all", "Todo"),
        ("music", "Música"),
        ("gaming", "Videojuegos"),
        ("tech", "Tecnología"),
        ("news", "Noticias"),
        ("sports", "Deportes"),
        ("science", "Ciencia"),
    ] {
        let href = if slug == "all" {
            "https://www.youtube.com/".to_owned()
        } else {
            format!("https://www.youtube.com/?megi_cat={slug}")
        };
        let cls = if active.eq_ignore_ascii_case(slug) {
            "chip active"
        } else {
            "chip"
        };
        let _ = write!(body, r#"<a class="{cls}" href="{href}">{label}</a>"#);
    }
    body.push_str(r#"</div><div class="grid">"#);
    if cards.is_empty() {
        body.push_str(
            r#"<div class="empty">No se pudieron cargar vídeos en este momento. Usa la barra de búsqueda superior.</div>"#,
        );
    } else {
        for card in cards {
            write_grid_card(&mut body, card);
        }
    }
    body.push_str("</div>");
    wrap_page("YouTube", "", &body)
}

/// Renders the YouTube Search results HTML page.
#[must_use]
pub fn build_search_html(query: &str, cards: &[YtVideoCard]) -> String {
    let escaped_q = escape_html(query);
    let mut body = format!(
        r#"<div class="page-col"><h1 class="sec-title">Resultados para &quot;{escaped_q}&quot;</h1>"#
    );
    if cards.is_empty() {
        body.push_str(r#"<div class="empty">No se encontraron vídeos para esta búsqueda.</div>"#);
    } else {
        for card in cards {
            let href = watch_href(&card.video_id);
            let thumb = escape_html(&effective_thumb(card));
            let title = escape_html(&card.title);
            let channel = escape_html(&card.channel);
            let dur = escape_html(&card.duration_text);
            let meta = join_meta(&[&card.views_text, &card.published_text]);
            let _ = write!(
                body,
                r#"<a class="search-row" href="{href}">
  <img class="search-thumb" src="{thumb}" width="320" height="180" alt="{title}">
  <div class="search-info">
    <div class="card-title">{title}</div>
    <div class="card-sub">{channel}</div>
    <div class="card-meta">{meta}</div>
    <div class="badge-inline">{dur}</div>
  </div>
</a>"#
            );
        }
    }
    body.push_str("</div>");
    // wrap_page escapes the title itself but inserts the search value raw
    // into an attribute: title takes raw text, search value takes escaped.
    let page_title = format!("{query} - YouTube");
    wrap_page(&page_title, &escaped_q, &body)
}

/// Renders a YouTube Channel HTML page.
#[must_use]
pub fn build_channel_html(channel: &YtChannelPage) -> String {
    let raw_name = if channel.name.is_empty() {
        "Canal de YouTube"
    } else {
        &channel.name
    };
    let name = escape_html(raw_name);
    let subs = escape_html(&channel.subscribers_text);
    let handle = escape_html(&channel.handle);
    let desc = escape_html(&truncate_chars(&channel.description, 260));
    let subline = join_meta(&[&handle, &subs]);
    let mut body = format!(
        r#"<div class="page-col">
  <div class="chan-head">
    <div class="chan-name">{name}</div>
    <div class="card-meta">{subline}</div>
    <div class="desc-text">{desc}</div>
  </div>
  <h2 class="sec-title">Vídeos recientes</h2>
  <div class="grid">"#
    );
    for card in &channel.videos {
        write_grid_card(&mut body, card);
    }
    body.push_str("</div></div>");
    wrap_page(&format!("{raw_name} - YouTube"), "", &body)
}

/// Renders the YouTube Watch / Shorts page with a native `<video id="megi-yt-player">` slot.
#[must_use]
pub fn build_watch_html(
    video_id: &str,
    meta: &YtWatchMeta,
    qualities: &[QualityStream],
    active_height: u32,
    start_secs: u64,
) -> String {
    let raw_title = if meta.title.is_empty() {
        "Reproducción de vídeo"
    } else {
        &meta.title
    };
    let title = escape_html(raw_title);
    let channel = escape_html(if meta.channel.is_empty() {
        "YouTube"
    } else {
        &meta.channel
    });
    let channel_href = if meta.channel_url.trim().is_empty() {
        "https://www.youtube.com/".to_owned()
    } else if meta.channel_url.starts_with('/') {
        format!("https://www.youtube.com{}", meta.channel_url)
    } else {
        meta.channel_url.clone()
    };
    let channel_href_esc = escape_html(&channel_href);
    let subs = escape_html(&meta.subscribers_text);
    let stats_line = join_meta(&[&meta.views_text, &meta.date_text]);
    let poster = format!(
        "https://i.ytimg.com/vi/{}/hqdefault.jpg",
        escape_html(video_id)
    );
    let safe_id = escape_html(video_id);

    let mut q_links = String::new();
    for q in qualities.iter().take(5) {
        let mut href = format!(
            "https://www.youtube.com/watch?v={safe_id}&megi_q={}",
            q.height
        );
        if start_secs > 0 {
            let _ = write!(href, "&t={start_secs}s");
        }
        let cls = if q.height == active_height {
            "q-pill active"
        } else {
            "q-pill"
        };
        let label = escape_html(&q.label);
        let _ = write!(q_links, r#"<a class="{cls}" href="{href}">{label}</a>"#);
    }

    let desc = escape_html(&truncate_chars(&meta.description, 800));
    let mut related_html = String::new();
    for rel in meta.related.iter().take(12) {
        let href = watch_href(&rel.video_id);
        let thumb = escape_html(&effective_thumb(rel));
        let rtitle = escape_html(&truncate_chars(&rel.title, 68));
        let rchan = escape_html(&rel.channel);
        let rdur = escape_html(&rel.duration_text);
        let rmeta = join_meta(&[&rel.views_text, &rdur]);
        let _ = write!(
            related_html,
            r#"<a class="rel-card" href="{href}">
  <img class="rel-thumb" src="{thumb}" width="128" height="72" alt="{rtitle}">
  <div class="rel-info">
    <div class="rel-title">{rtitle}</div>
    <div class="rel-sub">{rchan}</div>
    <div class="rel-sub">{rmeta}</div>
  </div>
</a>"#
        );
    }

    let body = format!(
        r#"<div class="watch-wrap">
  <div class="watch-main">
    <div class="player-box">
      <video id="megi-yt-player" width="740" height="416" poster="{poster}" controls></video>
    </div>
    <h1 class="watch-title">{title}</h1>
    <div class="watch-bar">
      <div class="watch-chan">
        <a class="chan-link" href="{channel_href_esc}">{channel}</a>
        <div class="card-meta">{subs}</div>
      </div>
      <div class="q-group">{q_links}</div>
    </div>
    <div class="hints">Controles: Click en barra inferior (Seek / Pausa / Volumen / Calidad / Pantalla completa) · Teclas: Espacio/K Pausa · J/L -/+10s · M Silencio · F Pantalla completa</div>
    <div class="desc-box">
      <div class="desc-stats">{stats_line}</div>
      <div class="desc-text">{desc}</div>
    </div>
  </div>
  <div class="watch-side">
    <div class="sec-title">A continuación</div>
    {related_html}
  </div>
</div>"#
    );
    wrap_page(&format!("{raw_title} - YouTube"), "", &body)
}

/// Renders an honest, clear error page when a YouTube video or feed cannot play.
#[must_use]
pub fn build_error_html(source_url: &str, reason: &str) -> String {
    let url_esc = escape_html(source_url);
    let reason_esc = escape_html(reason);
    let body = format!(
        r#"<div class="page-col">
  <div class="err-box">
    <h1 class="watch-title">No se pudo reproducir el vídeo</h1>
    <div class="desc-text">{reason_esc}</div>
    <div class="card-meta">{url_esc}</div>
    <div style="margin-top:14px;"><a class="chip active" href="https://www.youtube.com/">Volver al inicio de YouTube</a></div>
  </div>
</div>"#
    );
    wrap_page("YouTube - Error de reproducción", "", &body)
}

fn write_grid_card(out: &mut String, card: &YtVideoCard) {
    let href = watch_href(&card.video_id);
    let thumb = escape_html(&effective_thumb(card));
    let title = escape_html(&truncate_chars(&card.title, 72));
    let channel = escape_html(&card.channel);
    let meta = join_meta(&[&card.duration_text, &card.views_text, &card.published_text]);
    let _ = write!(
        out,
        r#"<a class="grid-card" href="{href}">
  <img class="grid-thumb" src="{thumb}" width="240" height="135" alt="{title}">
  <div class="card-title">{title}</div>
  <div class="card-sub">{channel}</div>
  <div class="card-meta">{meta}</div>
</a>"#
    );
}

fn watch_href(video_id: &str) -> String {
    format!("https://www.youtube.com/watch?v={}", escape_html(video_id))
}

fn effective_thumb(card: &YtVideoCard) -> String {
    if !card.thumbnail_url.trim().is_empty() {
        card.thumbnail_url.clone()
    } else {
        format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", card.video_id)
    }
}

fn join_meta(parts: &[&str]) -> String {
    let items: Vec<String> = parts
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(escape_html)
        .collect();
    items.join(" · ")
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut iter = text.chars();
    let head: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn wrap_page(title: &str, search_value: &str, body: &str) -> String {
    let safe_title = escape_html(title);
    format!(
        r#"<!doctype html><html lang="es"><head><meta charset="utf-8"><title>{safe_title}</title>
<style>
*{{box-sizing:border-box;margin:0;padding:0}}
body{{background:#0f0f0f;color:#f1f1f1;font-family:sans-serif;font-size:14px;line-height:1.4}}
a{{color:#f1f1f1;text-decoration:none}}
.topbar{{display:flex;align-items:center;justify-content:space-between;background:#0f0f0f;border-bottom:1px solid #272727;padding:10px 20px;gap:16px}}
.brand{{display:flex;align-items:center;gap:8px;font-size:18px;font-weight:bold;color:#ffffff}}
.brand-badge{{background:#ff0033;color:#ffffff;padding:3px 9px;border-radius:6px;font-size:13px;font-weight:bold}}
.search-form{{display:flex;align-items:center;gap:8px}}
.search-input{{width:380px;padding:7px 12px;border:1px solid #3c3c3c;border-radius:8px;background:#181818;color:#f1f1f1;font-size:14px}}
.search-btn{{padding:7px 16px;border:1px solid #3c3c3c;border-radius:8px;background:#2a2a2a;color:#f1f1f1;font-size:13px;font-weight:bold}}
.chips{{display:flex;flex-wrap:wrap;gap:8px;padding:14px 20px 6px 20px}}
.chip{{padding:6px 12px;border-radius:8px;background:#272727;color:#f1f1f1;font-size:13px}}
.chip.active{{background:#f1f1f1;color:#0f0f0f;font-weight:bold}}
.grid{{display:flex;flex-wrap:wrap;gap:16px;padding:14px 20px 28px 20px}}
.grid-card{{width:248px;display:flex;flex-direction:column;gap:6px;padding:6px;border-radius:10px;background:#161616}}
.grid-thumb{{display:block;border-radius:8px;background:#222222}}
.card-title{{font-size:14px;font-weight:bold;color:#f1f1f1;line-height:1.3}}
.card-sub{{font-size:12px;color:#aaaaaa}}
.card-meta{{font-size:12px;color:#8e8e8e}}
.page-col{{max-width:1100px;margin:16px auto;padding:0 20px;display:flex;flex-direction:column;gap:14px}}
.sec-title{{font-size:16px;font-weight:bold;color:#f1f1f1;margin-bottom:6px}}
.search-row{{display:flex;gap:16px;padding:10px;border-radius:10px;background:#161616}}
.search-thumb{{display:block;border-radius:8px;background:#222222}}
.search-info{{display:flex;flex-direction:column;gap:6px;flex:1}}
.badge-inline{{display:inline-block;padding:2px 6px;border-radius:4px;background:#272727;color:#f1f1f1;font-size:11px;width:64px;text-align:center}}
.watch-wrap{{display:flex;align-items:flex-start;gap:20px;max-width:1240px;margin:16px auto;padding:0 16px}}
.watch-main{{width:740px;display:flex;flex-direction:column;gap:10px}}
.player-box{{width:740px;height:416px;background:#000000;border-radius:10px;overflow:hidden}}
.watch-title{{font-size:19px;font-weight:bold;color:#f1f1f1;line-height:1.3}}
.watch-bar{{display:flex;align-items:center;justify-content:space-between;background:#1a1a1a;border:1px solid #2a2a2a;border-radius:10px;padding:10px 14px;gap:12px}}
.watch-chan{{display:flex;flex-direction:column;gap:2px}}
.chan-link{{font-size:14px;font-weight:bold;color:#ffffff}}
.q-group{{display:flex;flex-wrap:wrap;gap:6px}}
.q-pill{{padding:4px 9px;border-radius:6px;background:#272727;color:#dddddd;font-size:12px}}
.q-pill.active{{background:#ff0033;color:#ffffff;font-weight:bold}}
.hints{{font-size:11px;color:#999999;background:#151515;padding:6px 10px;border-radius:6px}}
.desc-box{{background:#1c1c1c;border-radius:10px;padding:12px 14px;display:flex;flex-direction:column;gap:6px}}
.desc-stats{{font-size:13px;font-weight:bold;color:#f1f1f1}}
.desc-text{{font-size:13px;color:#cccccc;line-height:1.45}}
.watch-side{{flex:1;min-width:260px;display:flex;flex-direction:column;gap:8px}}
.rel-card{{display:flex;gap:10px;padding:6px;border-radius:8px;background:#161616}}
.rel-thumb{{display:block;border-radius:6px;background:#222222}}
.rel-info{{display:flex;flex-direction:column;gap:3px;flex:1}}
.rel-title{{font-size:13px;font-weight:bold;color:#f1f1f1;line-height:1.25}}
.rel-sub{{font-size:11px;color:#aaaaaa}}
.chan-head,.err-box{{background:#181818;border:1px solid #2c2c2c;border-radius:12px;padding:18px;display:flex;flex-direction:column;gap:8px}}
.chan-name{{font-size:22px;font-weight:bold;color:#ffffff}}
.empty{{padding:28px;background:#181818;border-radius:10px;color:#aaaaaa}}
</style></head><body>
<div class="topbar">
  <a class="brand" href="https://www.youtube.com/"><span class="brand-badge">▶</span><span>YouTube</span></a>
  <form class="search-form" action="https://www.youtube.com/results" method="get">
    <input class="search-input" type="text" name="search_query" value="{search_value}" placeholder="Buscar en YouTube">
    <button class="search-btn" type="submit">Buscar</button>
  </form>
  <a class="chip" href="https://www.youtube.com/?megi_cat=music">Explorar</a>
</div>
{body}
</body></html>"#
    )
}
