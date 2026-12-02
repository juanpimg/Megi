use super::process::ValidatedResponse;
use super::*;
use crate::site::SiteKey;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

pub const MAX_PROCESS_RENDERERS: usize = 8;

static SLOT_TOKEN_COUNTER: AtomicU64 = AtomicU64::new(0);

fn derive_slot_token(site: &SiteKey) -> [u8; 32] {
    crate::site::derive_renderer_token(site, SLOT_TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// Effective site of a process render request. `base_override` wins for patched DOM.
pub fn request_process_site(request: &IpcRenderRequest) -> SiteKey {
    crate::site::site_key(request.base_override.as_deref().unwrap_or(&request.input))
}

pub use super::sandbox::{request_sandbox_allows_network, request_sandbox_read_path};

type TaggedResponse = (Option<u64>, ValidatedResponse);

enum SlotBackend {
    Process(ProcessRenderer),
    #[cfg(test)]
    Mock {
        alive: bool,
    },
}

impl SlotBackend {
    fn is_alive(&mut self) -> bool {
        match self {
            Self::Process(renderer) => renderer.is_alive(),
            #[cfg(test)]
            Self::Mock { alive } => *alive,
        }
    }

    fn write_request(
        &mut self,
        request: &IpcRenderRequest,
        site_token: [u8; 32],
    ) -> Result<(), IpcError> {
        match self {
            Self::Process(renderer) => renderer.write_request_with_token(request, site_token),
            #[cfg(test)]
            Self::Mock { alive } => {
                if *alive {
                    Ok(())
                } else {
                    Err(IpcError::Io("mock renderer dead".to_owned()))
                }
            }
        }
    }

    fn kill(&mut self) {
        match self {
            Self::Process(renderer) => renderer.kill(),
            #[cfg(test)]
            Self::Mock { alive } => *alive = false,
        }
    }

    fn kill_group(&mut self) {
        match self {
            Self::Process(renderer) => renderer.kill_group(),
            #[cfg(test)]
            Self::Mock { alive } => *alive = false,
        }
    }

    fn id(&self) -> u32 {
        match self {
            Self::Process(renderer) => renderer.id(),
            #[cfg(test)]
            Self::Mock { .. } => 0,
        }
    }
}

struct Slot {
    site: SiteKey,

    site_token: [u8; 32],
    backend: SlotBackend,
    responses: Receiver<ValidatedResponse>,
    pending: VecDeque<u64>,

    sent_at: VecDeque<(u64, Instant)>,
    last_used: u64,
}

impl Slot {
    fn take_pending(&mut self, generation: u64) {
        if self.pending.front() == Some(&generation) {
            self.pending.pop_front();
            self.sent_at.pop_front();
        } else if let Some(pos) = self.pending.iter().position(|&g| g == generation) {
            self.pending.remove(pos);
            self.sent_at.remove(pos);
        }
    }

    fn drain_into(&mut self, out: &mut Vec<TaggedResponse>) -> bool {
        loop {
            match self.responses.try_recv() {
                Ok(Ok(response)) => {
                    let generation = response.inner().generation;
                    self.take_pending(generation);
                    out.push((Some(generation), Ok(response)));
                }
                Ok(Err(error)) if error.is_fatal() => {
                    let first_gen = self.pending.pop_front();
                    self.sent_at.pop_front();
                    out.push((first_gen, Err(error.clone())));
                    while let Some(generation) = self.pending.pop_front() {
                        self.sent_at.pop_front();
                        out.push((Some(generation), Err(error.clone())));
                    }
                    return true;
                }
                Ok(Err(error)) => {
                    let generation = self.pending.pop_front();
                    self.sent_at.pop_front();
                    out.push((generation, Err(error)));
                }
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {
                    while let Some(generation) = self.pending.pop_front() {
                        self.sent_at.pop_front();
                        out.push((
                            Some(generation),
                            Err(IpcError::Io("renderer died".to_owned())),
                        ));
                    }
                    return true;
                }
            }
        }
    }
}

pub struct ProcessRenderPool {
    slots: Vec<Slot>,
    max: usize,
    clock: u64,
    evictions: usize,
    recoveries: usize,
    retired_events: Vec<TaggedResponse>,

    executable: Option<std::path::PathBuf>,

    args: Vec<String>,
}

impl ProcessRenderPool {
    pub fn new(max: usize) -> Self {
        Self::with_executable(max, None)
    }

    pub fn with_executable(max: usize, executable: Option<std::path::PathBuf>) -> Self {
        Self::with_executable_and_args(max, executable, vec!["--megi-ipc-worker".to_owned()])
    }

    pub fn with_executable_and_args(
        max: usize,
        executable: Option<std::path::PathBuf>,
        args: Vec<String>,
    ) -> Self {
        Self {
            slots: Vec::new(),
            max: max.clamp(1, MAX_PROCESS_RENDERERS),
            clock: 0,
            evictions: 0,
            recoveries: 0,
            retired_events: Vec::new(),
            executable,
            args,
        }
    }

    fn retire_slot(&mut self, mut slot: Slot, reason: &str) {
        let _ = slot.drain_into(&mut self.retired_events);
        while let Some(generation) = slot.pending.pop_front() {
            let _ = slot.sent_at.pop_front();
            self.retired_events
                .push((Some(generation), Err(IpcError::Io(reason.to_owned()))));
        }
        drop(slot.backend);
    }

    #[cfg(test)]
    fn push_mock_slot_for_test(
        &mut self,
        site: SiteKey,
        responses: Receiver<ValidatedResponse>,
        alive: bool,
    ) {
        self.clock = self.clock.saturating_add(1);
        self.slots.push(Slot {
            site_token: derive_slot_token(&site),
            site,
            backend: SlotBackend::Mock { alive },
            responses,
            pending: VecDeque::new(),
            sent_at: VecDeque::new(),
            last_used: self.clock,
        });
    }

    fn spawn_renderer(
        &self,
        allow_network: bool,
        read_path: Option<&Path>,
        site_token: [u8; 32],
    ) -> Result<(ProcessRenderer, Receiver<ValidatedResponse>), IpcError> {
        match &self.executable {
            Some(path) => ProcessRenderer::spawn_with_reader_from_args_with_network_and_token(
                path,
                &self.args,
                allow_network,
                read_path,
                site_token,
            ),
            None => ProcessRenderer::spawn_with_reader_from_args_with_network_and_token(
                &std::env::current_exe().map_err(|error| IpcError::Io(error.to_string()))?,
                &self.args,
                allow_network,
                read_path,
                site_token,
            ),
        }
    }

    pub fn send(&mut self, request: IpcRenderRequest) -> Result<(), IpcError> {
        let site = request_process_site(&request);
        let allow_network = request_sandbox_allows_network(&request);
        let read_path = request_sandbox_read_path(&request);
        self.clock = self.clock.saturating_add(1);
        let existing = self.slots.iter().position(|slot| slot.site == site);

        if let Some(index) = existing
            && !self.slots[index].backend.is_alive()
        {
            let dead = self.slots.remove(index);
            self.retire_slot(dead, "renderer died");
            self.recoveries = self.recoveries.saturating_add(1);
        }
        let index = match self.slots.iter().position(|slot| slot.site == site) {
            Some(index) => index,
            None if self.slots.len() < self.max => {
                let site_token = derive_slot_token(&site);
                let (renderer, responses) =
                    self.spawn_renderer(allow_network, read_path.as_deref(), site_token)?;
                self.slots.push(Slot {
                    site: site.clone(),
                    site_token,
                    backend: SlotBackend::Process(renderer),
                    responses,
                    pending: VecDeque::new(),
                    sent_at: VecDeque::new(),
                    last_used: self.clock,
                });
                self.slots.len() - 1
            }
            None => {
                let index = self
                    .slots
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, slot)| slot.last_used)
                    .map(|(index, _)| index)
                    .expect("non-empty pool");
                let site_token = derive_slot_token(&site);
                let (renderer, responses) =
                    self.spawn_renderer(allow_network, read_path.as_deref(), site_token)?;
                let old = std::mem::replace(
                    &mut self.slots[index],
                    Slot {
                        site: site.clone(),
                        site_token,
                        backend: SlotBackend::Process(renderer),
                        responses,
                        pending: VecDeque::new(),
                        sent_at: VecDeque::new(),
                        last_used: self.clock,
                    },
                );
                self.retire_slot(old, "renderer evicted");
                self.evictions = self.evictions.saturating_add(1);
                index
            }
        };
        self.slots[index].last_used = self.clock;
        let site_token = self.slots[index].site_token;
        self.slots[index]
            .backend
            .write_request(&request, site_token)?;
        self.slots[index].pending.push_back(request.generation);
        self.slots[index]
            .sent_at
            .push_back((request.generation, Instant::now()));
        Ok(())
    }

    pub fn drain_tagged(&mut self) -> Vec<TaggedResponse> {
        let now = Instant::now();
        let mut timed_out = Vec::new();
        for (index, slot) in self.slots.iter().enumerate() {
            if let Some((_, sent)) = slot.sent_at.front()
                && now.duration_since(*sent) >= RENDER_WATCHDOG_TIMEOUT
            {
                timed_out.push((index, slot.pending.iter().copied().collect::<Vec<u64>>()));
            }
        }
        for (index, generations) in timed_out.into_iter().rev() {
            let mut slot = self.slots.remove(index);
            slot.backend.kill_group();
            for generation in generations {
                self.retired_events
                    .push((Some(generation), Err(IpcError::Watchdog(generation))));
            }
            drop(slot);
            self.recoveries = self.recoveries.saturating_add(1);
        }

        let mut out = std::mem::take(&mut self.retired_events);
        let mut dead = Vec::new();
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if slot.drain_into(&mut out) {
                dead.push(index);
            }
        }
        for index in dead.into_iter().rev() {
            let slot = self.slots.remove(index);
            drop(slot.backend);
            self.recoveries = self.recoveries.saturating_add(1);
        }
        out
    }

    pub fn drain(&mut self) -> Vec<ValidatedResponse> {
        self.drain_tagged()
            .into_iter()
            .map(|(_, response)| response)
            .collect()
    }

    pub fn sites(&self) -> Vec<SiteKey> {
        self.slots.iter().map(|slot| slot.site.clone()).collect()
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn evictions(&self) -> usize {
        self.evictions
    }

    pub fn recoveries(&self) -> usize {
        self.recoveries
    }

    pub fn pids(&self) -> Vec<u32> {
        self.slots.iter().map(|slot| slot.backend.id()).collect()
    }

    pub fn kill_child(&mut self, site: &SiteKey) -> bool {
        if let Some(slot) = self.slots.iter_mut().find(|slot| &slot.site == site) {
            slot.backend.kill();
            true
        } else {
            false
        }
    }

    pub fn join(self) {
        for slot in self.slots {
            drop(slot.backend);
        }
    }
}

#[cfg(test)]
#[path = "process_pool_tests.rs"]
mod tests;
