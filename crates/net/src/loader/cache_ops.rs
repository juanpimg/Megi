//! Cache/push management methods for `ResourceLoader` (split from
//! `loader/core` for the per-file size cap).

use super::*;

impl ResourceLoader {
    /// Transfers the server-pushed preloads of `other` into this loader.
    ///
    /// Render uses two loaders per render (document + subresources) that share the same
    /// load session: pushes received while fetching the document must be visible to the
    /// subresource loader. Caps of `self` are applied while transferring.
    pub fn absorb_pushes_from(&mut self, other: &mut ResourceLoader) {
        for (key, resource) in other.push_cache.drain() {
            let bytes = resource.bytes.len();
            if self.push_cache.len() >= self.options.max_pushed_resources
                || self.pushed_bytes.saturating_add(bytes) > self.options.max_pushed_total
            {
                self.pushed_discarded += 1;
                continue;
            }
            self.pushed_bytes = self.pushed_bytes.saturating_add(bytes);
            self.push_cache.insert(key, resource);
        }
        other.pushed_bytes = 0;
    }

    /// Returns `true` when `url` has a server-pushed preload waiting in this load session.
    pub fn cache_key_is_preloaded(&self, url: &Url) -> bool {
        self.push_cache.contains_key(&url.cache_key())
    }

    /// Fetches a navigation GET (following redirects) with pooled connections.
    ///
    /// The final hop's keep-alive connection stays in this loader's pool, so a caller can
    /// transfer the warm pool to the loader that serves the page's subresources. Keeping the
    /// pool behind this method avoids exposing the connection store as a field.
    pub fn fetch_navigation_pooled(&mut self, url: &Url) -> Result<Response, FetchError> {
        // M7 Network domain: a navigation is a real request of this load session.
        let started = Instant::now();
        let result =
            crate::http::fetch_pooled_following_redirects(url, &self.options, &mut self.h1_pool);
        match &result {
            Ok(response) => {
                let resource = Resource {
                    status: response.status,
                    url: response.final_url.clone(),
                    bytes: response.body.clone(),
                    content_type: mime::resolve_content_type(&response.headers, &response.body),
                };
                self.record_network_event(NetworkEvent::from_resource(
                    &resource,
                    "GET",
                    false,
                    started.elapsed(),
                ));
            }
            Err(error) => self.record_network_event(NetworkEvent {
                url: url.as_str().to_owned(),
                method: "GET".to_owned(),
                status: 0,
                content_type: String::new(),
                encoded_bytes: 0,
                from_cache: false,
                duration: started.elapsed(),
                error: Some(error.to_string()),
            }),
        }
        result
    }

    /// Transfers the warmed keep-alive pool of `other` into this loader. Both loaders belong
    /// to one load session (document + subresources), so a connection established by the
    /// navigation request is reusable by the CSS/script/image fetches that follow it.
    pub fn absorb_pool_from(&mut self, other: &mut ResourceLoader) {
        self.h1_pool = std::mem::take(&mut other.h1_pool);
    }

    /// Number of server-pushed resources dropped because a push cap was exceeded.
    pub const fn pushed_discarded(&self) -> usize {
        self.pushed_discarded
    }

    /// Stores server-pushed responses fetched by a caller that used [`crate::http::fetch`]
    /// directly (the render document loader) so subresource loads can consume them.
    pub fn absorb_pushed(&mut self, pushed: Vec<crate::http::PushedResponse>) {
        self.store_pushed(pushed);
    }

    /// Stores server-pushed responses for later [`Self::load`] calls.
    ///
    /// Only resources from HTTP/2 connections of the fetch that produced them are stored
    /// (the loader is a per-load-session object in render), with the
    /// `FetchOptions::{max_pushed_*,accept_push}` caps. Entries are consumed once so a
    /// later real request still goes to the network.
    pub(super) fn store_pushed(&mut self, pushed: Vec<crate::http::PushedResponse>) {
        for pushed in pushed {
            // Pushed responses are real responses: a cross-origin push must pass the same
            // CORS check as a normal fetch BEFORE its `Set-Cookie` lands in the jar —
            // otherwise a hostile h2 server plants cookies via rejected pushes (w2-net-001).
            // Only CORS-approved pushes reach `push_cache` served by `load()` (#652).
            if let Some(origin) = self.options.origin.as_deref()
                // A push is a preload candidate, not a credentialed response: it is only served
                // to a same-origin/CORS-approved consumer, so the credential flag stays false.
                && crate::cors::validate_response(&pushed.url, origin, &pushed.headers, false)
                    .is_err()
            {
                self.pushed_discarded += 1;
                continue;
            }
            if let Some(jar) = &self.options.cookie_jar {
                jar.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .store_from_response(&pushed.url, &pushed.headers);
            }
            let bytes = pushed.body.len();
            if pushed.body.len() > self.options.max_pushed_body
                || self.push_cache.len() >= self.options.max_pushed_resources
                || self.pushed_bytes.saturating_add(bytes) > self.options.max_pushed_total
            {
                self.pushed_discarded += 1;
                continue;
            }
            let content_type = pushed
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
                .map(|(_, value)| value.split(';').next().unwrap_or("").trim().to_owned())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| mime::sniff(&pushed.body).mime_type().to_owned());
            let key = pushed.url.cache_key();
            // Subtract the replaced entry's bytes before adding the new one (#1258).
            if let Some(old) = self.push_cache.get(&key) {
                self.pushed_bytes = self.pushed_bytes.saturating_sub(old.bytes.len());
            }
            self.push_cache.insert(
                key,
                Arc::new(Resource {
                    status: 200,
                    url: pushed.url,
                    content_type,
                    bytes: pushed.body,
                }),
            );
            self.pushed_bytes = self.pushed_bytes.saturating_add(bytes);
        }
    }
}
