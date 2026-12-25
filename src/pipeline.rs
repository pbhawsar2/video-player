use crate::config::snap_speed;
use gstreamer as gst;
use gstreamer::prelude::*;
use gtk4::gdk;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// 1 MiB read chunks for `filesrc` (256x fewer NVMe read() syscalls than the 4 KiB default,
/// allowing NVMe APST autonomous power state transitions to sleep between bursts).
const LOCAL_SSD_BLOCKSIZE_BYTES: u32 = 1_048_576;

#[derive(Debug, Clone)]
pub enum PlayerEvent {
    Error(String),
    Eos,
    Buffering(i32),
    VideoDimensions(u32, u32),
}

enum BusEvent {
    Buffering(i32),
    AsyncDone,
    Eos,
    Error(String),
}

enum PipelineCmd {
    Open(u64, String),
    SetPlaying(bool),
    SetRate(f64),
    Bus(u64, BusEvent),
    Seek(f64),
    Skip(f64),
    SyncAudio,
    WakeUi,
    Stop,
    Shutdown,
}

struct WorkerShared {
    video_sink: gst::Element,
    generation: AtomicU64,
    events: Mutex<Vec<(u64, PlayerEvent)>>,
    on_event: Arc<Mutex<Option<Box<dyn Fn() + Send + Sync>>>>,
    event_wake_pending: Arc<AtomicBool>,
    want_playing: Arc<AtomicBool>,
    is_buffering: Arc<AtomicBool>,
    ui_visible: Arc<AtomicBool>,
    pos_ns: Arc<AtomicU64>,
    dur_ns: Arc<AtomicU64>,
    open_ready_ms: Arc<AtomicU64>,
    rate_bits: Arc<AtomicU64>,
    volume_bits: Arc<AtomicU64>,
    desired_muted: Arc<AtomicBool>,
    decoders: Arc<Mutex<(String, String)>>,
    caps_summary: Arc<Mutex<CapsSummary>>,
    active_vol: Arc<Mutex<Option<gst::Element>>>,
}

#[derive(Debug, Clone, Default)]
pub struct CapsSummary {
    pub memory_path: String,
    pub drm_format: String,
    pub resolution: String,
    pub width: u32,
    pub height: u32,
}

pub struct PlayerEngine {
    cmd_tx: mpsc::Sender<PipelineCmd>,
    shared: Arc<WorkerShared>,
    paintable: gdk::Paintable,
}

impl PlayerEngine {
    pub fn new(initial_volume: f64, initial_rate: f64) -> Result<Self, String> {
        let video_sink = gst::ElementFactory::make("gtk4paintablesink")
            .name("vp_vsink")
            .property("sync", true)
            .property("enable-last-sample", false)
            // Default 5ms is shorter than a single 60Hz/144Hz frame and causes spurious drops on
            // minor Wayland compositor jitter; 20ms matches standard GstVideoSink lateness budget.
            .property("max-lateness", 20_000_000i64)
            .build()
            .map_err(|e| format!("Failed to create gtk4paintablesink: {e}"))?;

        let paintable = video_sink.property::<gdk::Paintable>("paintable");
        let rate = snap_speed(initial_rate);
        let vol = if initial_volume.is_finite() {
            initial_volume.clamp(0.0, 1.5)
        } else {
            0.85
        };

        let shared = Arc::new(WorkerShared {
            video_sink,
            generation: AtomicU64::new(0),
            events: Mutex::new(Vec::new()),
            on_event: Arc::new(Mutex::new(None)),
            event_wake_pending: Arc::new(AtomicBool::new(false)),
            want_playing: Arc::new(AtomicBool::new(false)),
            is_buffering: Arc::new(AtomicBool::new(false)),
            ui_visible: Arc::new(AtomicBool::new(true)),
            pos_ns: Arc::new(AtomicU64::new(0)),
            dur_ns: Arc::new(AtomicU64::new(0)),
            open_ready_ms: Arc::new(AtomicU64::new(0)),
            rate_bits: Arc::new(AtomicU64::new(rate.to_bits())),
            volume_bits: Arc::new(AtomicU64::new(vol.to_bits())),
            desired_muted: Arc::new(AtomicBool::new(false)),
            decoders: Arc::new(Mutex::new(("idle".into(), "idle".into()))),
            caps_summary: Arc::new(Mutex::new(CapsSummary::default())),
            active_vol: Arc::new(Mutex::new(None)),
        });

        let (cmd_tx, cmd_rx) = mpsc::channel::<PipelineCmd>();
        let worker_shared = Arc::clone(&shared);
        let worker_cmd_tx = cmd_tx.clone();

        std::thread::Builder::new()
            .name("vp-gst-actor".into())
            .spawn(move || {
                run_pipeline_actor(cmd_rx, worker_cmd_tx, worker_shared);
            })
            .map_err(|e| format!("Failed to spawn GStreamer actor thread: {e}"))?;

        Ok(Self {
            cmd_tx,
            shared,
            paintable,
        })
    }

    pub fn paintable(&self) -> &gdk::Paintable {
        &self.paintable
    }

    pub fn video_sink(&self) -> &gst::Element {
        &self.shared.video_sink
    }

    pub fn decoders_snapshot(&self) -> (String, String) {
        self.shared
            .decoders
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| ("idle".into(), "idle".into()))
    }

    pub fn caps_snapshot(&self) -> CapsSummary {
        self.shared
            .caps_summary
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn open_ready_ms(&self) -> u64 {
        self.shared.open_ready_ms.load(Ordering::Acquire)
    }

    pub fn set_event_callback<F>(&self, cb: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        if let Ok(mut slot) = self.shared.on_event.lock() {
            *slot = Some(Box::new(cb));
        }
    }

    pub fn drain_events(&self) -> Vec<PlayerEvent> {
        self.shared
            .event_wake_pending
            .store(false, Ordering::Release);
        if let Ok(mut q) = self.shared.events.lock() {
            let current = self.shared.generation.load(Ordering::Acquire);
            q.drain(..)
                .filter_map(|(id, ev)| (id == current).then_some(ev))
                .collect()
        } else {
            Vec::new()
        }
    }

    pub fn open(&self, uri: &str) -> Result<(), String> {
        let id = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.shared.want_playing.store(true, Ordering::Release);
        self.shared.is_buffering.store(false, Ordering::Release);
        self.shared.pos_ns.store(0, Ordering::Release);
        self.shared.dur_ns.store(0, Ordering::Release);
        self.shared.open_ready_ms.store(0, Ordering::Release);
        self.cmd_tx
            .send(PipelineCmd::Open(id, uri.to_string()))
            .map_err(|e| format!("Pipeline actor closed: {e}"))
    }

    pub fn stop(&self) {
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        self.shared.want_playing.store(false, Ordering::Release);
        self.shared.is_buffering.store(false, Ordering::Release);
        let _ = self.cmd_tx.send(PipelineCmd::Stop);
    }

    pub fn set_playing(&self, playing: bool) {
        self.shared.want_playing.store(playing, Ordering::Release);
        let _ = self.cmd_tx.send(PipelineCmd::SetPlaying(playing));
    }

    pub fn is_playing(&self) -> bool {
        self.shared.want_playing.load(Ordering::Acquire)
    }

    /// Notify the actor whether the bottom seek bar is currently visible.
    /// When false, the actor stops 250ms position polling completely to save CPU wakeups.
    pub fn set_ui_visible(&self, visible: bool) {
        let prev = self.shared.ui_visible.swap(visible, Ordering::AcqRel);
        if visible && !prev {
            let _ = self.cmd_tx.send(PipelineCmd::WakeUi);
        }
    }

    pub fn set_rate(&self, rate: f64) {
        let snapped = snap_speed(rate);
        self.shared
            .rate_bits
            .store(snapped.to_bits(), Ordering::Release);
        let _ = self.cmd_tx.send(PipelineCmd::SetRate(snapped));
    }

    pub fn rate(&self) -> f64 {
        f64::from_bits(self.shared.rate_bits.load(Ordering::Acquire))
    }

    pub fn position_and_duration_secs(&self) -> (f64, f64) {
        let pos = self.shared.pos_ns.load(Ordering::Acquire) as f64 / 1e9;
        let dur = self.shared.dur_ns.load(Ordering::Acquire) as f64 / 1e9;
        (pos, dur)
    }

    pub fn seek_secs(&self, target_secs: f64) {
        if target_secs.is_finite() {
            let _ = self.cmd_tx.send(PipelineCmd::Seek(target_secs));
        }
    }

    pub fn skip_secs(&self, delta: f64) {
        if delta.is_finite() {
            let _ = self.cmd_tx.send(PipelineCmd::Skip(delta));
        }
    }

    pub fn set_volume(&self, volume: f64) {
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, 1.5)
        } else {
            0.85
        };
        self.shared
            .volume_bits
            .store(clamped.to_bits(), Ordering::Release);
        let _ = self.cmd_tx.send(PipelineCmd::SyncAudio);
    }

    pub fn set_muted(&self, muted: bool) {
        self.shared.desired_muted.store(muted, Ordering::Release);
        let _ = self.cmd_tx.send(PipelineCmd::SyncAudio);
    }
}

impl Drop for PlayerEngine {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(PipelineCmd::Shutdown);
    }
}

fn run_pipeline_actor(
    cmd_rx: mpsc::Receiver<PipelineCmd>,
    cmd_tx: mpsc::Sender<PipelineCmd>,
    shared: Arc<WorkerShared>,
) {
    let mut generation = 0;
    let mut active_pipe: Option<gst::Pipeline> = None;
    let mut current_rate = f64::from_bits(shared.rate_bits.load(Ordering::Acquire));
    let mut pending_rate_apply = false;
    let mut pending_seek: Option<f64> = None;
    let mut meta_resolved = false;
    let mut dims_emitted = false;
    let mut open_started_at: Option<Instant> = None;

    loop {
        // Bus events and commands wake the actor, including when paused or
        // hidden. Keep a deadline during preroll even if playback was paused.
        let poll = open_started_at.is_some()
            || (active_pipe.is_some()
                && shared.want_playing.load(Ordering::Acquire)
                && (shared.ui_visible.load(Ordering::Acquire) || !meta_resolved));
        let first_cmd = if poll {
            match cmd_rx.recv_timeout(Duration::from_millis(250)) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match cmd_rx.recv() {
                Ok(c) => Some(c),
                Err(_) => break,
            }
        };

        let mut latest_open: Option<String> = None;
        let mut skip = 0.0;
        let mut error = None;
        let mut eos = false;
        let mut latest_seek: Option<f64> = None;
        let mut latest_play: Option<bool> = None;
        let mut latest_rate: Option<f64> = None;
        let mut latest_buf: Option<i32> = None;
        let mut got_async_done = false;
        let mut do_stop = false;
        let mut do_shutdown = false;
        let mut sync_audio = false;
        let mut refresh_position = first_cmd.is_none();

        let mut process_cmd = |cmd: PipelineCmd| match cmd {
            PipelineCmd::Open(id, uri) => {
                generation = id;
                error = None;
                eos = false;
                got_async_done = false;
                latest_buf = None;
                latest_play = None;
                skip = 0.0;
                latest_open = Some(uri);
                latest_seek = None;
                do_stop = false;
            }
            PipelineCmd::Stop => {
                latest_open = None;
                latest_seek = None;
                do_stop = true;
            }
            PipelineCmd::SetPlaying(p) => latest_play = Some(p),
            PipelineCmd::SetRate(r) => latest_rate = Some(r),
            PipelineCmd::Bus(id, event) => {
                if id == generation && !do_stop {
                    match event {
                        BusEvent::Buffering(pct) => latest_buf = Some(pct),
                        BusEvent::AsyncDone => got_async_done = true,
                        BusEvent::Eos => eos = true,
                        BusEvent::Error(e) => {
                            error.get_or_insert(e);
                        }
                    }
                }
            }
            PipelineCmd::Seek(t) => {
                latest_seek = Some(t);
                skip = 0.0;
                eos = false;
            }
            PipelineCmd::Skip(delta) => {
                skip += delta;
                eos = false;
            }
            PipelineCmd::SyncAudio => sync_audio = true,
            PipelineCmd::WakeUi => refresh_position = true,
            PipelineCmd::Shutdown => do_shutdown = true,
        };

        if let Some(c) = first_cmd {
            process_cmd(c);
        }
        while let Ok(c) = cmd_rx.try_recv() {
            process_cmd(c);
        }

        if do_shutdown {
            teardown_pipeline(&mut active_pipe, &shared);
            break;
        }

        if do_stop {
            latest_buf = None;
            got_async_done = false;
            generation = 0;
            open_started_at = None;
            teardown_pipeline(&mut active_pipe, &shared);
            pending_rate_apply = false;
            pending_seek = None;
            meta_resolved = false;
            dims_emitted = false;
        }

        if let Some(uri) = latest_open {
            teardown_pipeline(&mut active_pipe, &shared);
            shared.is_buffering.store(false, Ordering::Release);
            shared.open_ready_ms.store(0, Ordering::Release);
            pending_rate_apply = (current_rate - 1.0).abs() > 0.01;
            pending_seek = None;
            meta_resolved = false;
            dims_emitted = false;
            open_started_at = Some(Instant::now());
            match build_and_start_pipeline(&uri, generation, &cmd_tx, &shared) {
                Ok(pipe) => {
                    active_pipe = Some(pipe);
                }
                Err(err) => {
                    pending_rate_apply = false;
                    error = Some(err);
                }
            }
        }

        if open_started_at.is_some_and(|t| t.elapsed() > Duration::from_secs(30)) && !got_async_done
        {
            error = Some("Timed out while opening the video".into());
        }
        if let Some(message) = error.filter(|_| generation != 0) {
            teardown_pipeline(&mut active_pipe, &shared);
            open_started_at = None;
            push_event(&shared, generation, PlayerEvent::Error(message));
            generation = 0;
            continue;
        }
        if eos && active_pipe.is_some() {
            push_event(&shared, generation, PlayerEvent::Eos);
        }
        if got_async_done {
            if let Some(t0) = open_started_at.take() {
                let ms = t0.elapsed().as_millis().max(1) as u64;
                shared.open_ready_ms.store(ms, Ordering::Release);
            }
        }

        if let Some(pct) = latest_buf {
            let buff = pct < 100;
            shared.is_buffering.store(buff, Ordering::Release);
            if let Some(ref pipe) = active_pipe {
                let target = if !buff && shared.want_playing.load(Ordering::Acquire) {
                    gst::State::Playing
                } else {
                    gst::State::Paused
                };
                let _ = pipe.set_state(target);
            }
            push_event(&shared, generation, PlayerEvent::Buffering(pct));
        }

        if let Some(play) = latest_play {
            if let Some(ref pipe) = active_pipe {
                let target = if play && !shared.is_buffering.load(Ordering::Acquire) {
                    gst::State::Playing
                } else {
                    gst::State::Paused
                };
                let _ = pipe.set_state(target);
            }
        }

        if let Some(new_rate) = latest_rate {
            current_rate = snap_speed(new_rate);
            pending_rate_apply = true;
        }
        if let Some(ref pipe) = active_pipe {
            // The cached position deliberately stops updating when the OSD hides.
            if skip != 0.0 {
                let pos = latest_seek
                    .or(pending_seek)
                    .or_else(|| {
                        pipe.query_position::<gst::ClockTime>()
                            .map(|v| v.nseconds() as f64 / 1e9)
                    })
                    .unwrap_or_else(|| shared.pos_ns.load(Ordering::Acquire) as f64 / 1e9);
                latest_seek = Some(pos + skip);
            }
            if latest_seek.is_some() {
                pending_seek = latest_seek;
            }
            if (latest_rate.is_some() || latest_seek.is_some() || got_async_done)
                && (pending_rate_apply || pending_seek.is_some())
                && apply_rate_seek(pipe, current_rate, pending_seek, &shared)
            {
                pending_seek = None;
                pending_rate_apply = false;
            }
        }

        if sync_audio {
            let dv = f64::from_bits(shared.volume_bits.load(Ordering::Acquire));
            let dm = shared.desired_muted.load(Ordering::Acquire);
            let volume = shared.active_vol.lock().ok().and_then(|v| v.clone());
            if let Some(vol) = volume {
                vol.set_property("volume", dv);
                vol.set_property("mute", dm);
            }
        }

        if let Some(ref pipe) = active_pipe {
            if got_async_done
                || ((refresh_position || latest_play.is_some())
                    && shared.ui_visible.load(Ordering::Acquire))
            {
                if let Some(pos) = pipe.query_position::<gst::ClockTime>() {
                    shared.pos_ns.store(pos.nseconds(), Ordering::Release);
                }
            }
            if !meta_resolved || got_async_done {
                if let Some(dur) = pipe.query_duration::<gst::ClockTime>() {
                    shared.dur_ns.store(dur.nseconds(), Ordering::Release);
                }
                let (vdec, adec) = find_active_decoders(pipe);
                if let Ok(mut g) = shared.decoders.lock() {
                    if !vdec.is_empty() {
                        g.0 = vdec.clone();
                    }
                    if !adec.is_empty() {
                        g.1 = adec;
                    }
                }
                let (w, h) = update_caps_summary(&shared);
                if w > 0 && h > 0 && !dims_emitted {
                    dims_emitted = true;
                    push_event(&shared, generation, PlayerEvent::VideoDimensions(w, h));
                }
                if !vdec.is_empty() && w > 0 && shared.dur_ns.load(Ordering::Acquire) > 0 {
                    meta_resolved = true;
                }
            }
        }
    }
}

/// Accurate seeks work within long GOPs where keyframe snapping can jump back to zero.
fn apply_rate_seek(
    pipe: &gst::Pipeline,
    rate: f64,
    explicit_secs: Option<f64>,
    shared: &WorkerShared,
) -> bool {
    let state = pipe.current_state();
    if matches!(state, gst::State::Null | gst::State::Ready) {
        return false;
    }
    let target = match explicit_secs {
        Some(s) => {
            let duration = shared.dur_ns.load(Ordering::Acquire) as f64 / 1e9;
            let Some(seconds) = crate::core::playback::seek_target(s, duration) else {
                return false;
            };
            gst::ClockTime::from_nseconds((seconds * 1e9) as u64)
        }
        None => pipe.query_position::<gst::ClockTime>().unwrap_or_else(|| {
            gst::ClockTime::from_nseconds(shared.pos_ns.load(Ordering::Acquire))
        }),
    };
    let flags = gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE;
    if pipe
        .seek(
            rate,
            flags,
            gst::SeekType::Set,
            target,
            gst::SeekType::None,
            gst::ClockTime::NONE,
        )
        .is_ok()
    {
        shared.pos_ns.store(target.nseconds(), Ordering::Release);
        true
    } else {
        false
    }
}

fn push_event(shared: &WorkerShared, generation: u64, ev: PlayerEvent) {
    if let Ok(mut q) = shared.events.lock() {
        q.push((generation, ev));
    }
    if !shared.event_wake_pending.swap(true, Ordering::AcqRel) {
        if let Ok(cb) = shared.on_event.lock() {
            if let Some(ref f) = *cb {
                f();
            }
        }
    }
}

fn teardown_pipeline(active_pipe: &mut Option<gst::Pipeline>, shared: &WorkerShared) {
    if let Some(pipe) = active_pipe.take() {
        if let Some(bus) = pipe.bus() {
            bus.unset_sync_handler();
        }
        let _ = pipe.set_state(gst::State::Null);
        let _ = pipe.remove(&shared.video_sink);
        let _ = shared.video_sink.set_state(gst::State::Null);
    }
    if let Ok(mut v) = shared.active_vol.lock() {
        *v = None;
    }
    shared.pos_ns.store(0, Ordering::Release);
    shared.dur_ns.store(0, Ordering::Release);
    if let Ok(mut g) = shared.decoders.lock() {
        *g = ("idle".into(), "idle".into());
    }
    if let Ok(mut c) = shared.caps_summary.lock() {
        *c = CapsSummary::default();
    }
}

fn build_and_start_pipeline(
    uri: &str,
    generation: u64,
    cmd_tx: &mpsc::Sender<PipelineCmd>,
    shared: &Arc<WorkerShared>,
) -> Result<gst::Pipeline, String> {
    let pipe = gst::Pipeline::new();
    let is_local = uri.starts_with("file://");

    // Throttle software AV1 decoder (`dav1ddec`) before it enters PAUSED/PLAYING so it doesn't
    // spawn all 16 logical threads or buffer 16 frames (reduces CPU boost spikes & fan spin on AV1).
    pipe.connect_deep_element_added(|_bin, _sub_bin, elem| {
        if elem
            .factory()
            .is_some_and(|f| f.name().as_str() == "dav1ddec")
        {
            let on_battery = crate::telemetry::read_battery_info()
                .1
                .contains("Discharging");
            let threads: u32 = if on_battery { 4 } else { 6 };
            if elem.has_property("n-threads") {
                elem.set_property("n-threads", threads);
            }
            if elem.has_property("max-frame-delay") {
                elem.set_property("max-frame-delay", 2i64);
            }
        }
    });

    let vqueue = gst::ElementFactory::make("queue")
        .name("vqueue")
        .property("max-size-buffers", 3u32)
        .property("max-size-bytes", 0u32)
        .property("max-size-time", 0u64)
        .build()
        .map_err(|e| format!("Failed to create video queue: {e}"))?;

    pipe.add_many([&vqueue, &shared.video_sink])
        .map_err(|e| format!("Failed to add video sink branch: {e}"))?;
    gst::Element::link_many([&vqueue, &shared.video_sink])
        .map_err(|e| format!("Failed to link vqueue -> gtk4paintablesink: {e}"))?;

    let mut dec_builder = gst::ElementFactory::make("uridecodebin3")
        .name("vsrc")
        .property("uri", uri)
        .property("use-buffering", !is_local);
    if !is_local {
        dec_builder = dec_builder.property("buffer-duration", 8_000_000_000i64);
    }
    let vsrc = dec_builder
        .build()
        .map_err(|e| format!("Failed to create uridecodebin3: {e}"))?;

    // Optimize NVMe SSD active power on local files (1 MiB sequential read blocks instead of 4 KiB)
    // and enforce sane network timeouts on remote streams.
    vsrc.connect("source-setup", false, move |vals| {
        if let Ok(src) = vals[1].get::<gst::Element>() {
            if is_local {
                if src.has_property("blocksize") {
                    src.set_property("blocksize", LOCAL_SSD_BLOCKSIZE_BYTES);
                }
            } else {
                if src.has_property_with_type("timeout", u32::static_type()) {
                    src.set_property("timeout", 15u32);
                }
                if src.has_property_with_type("retries", i32::static_type()) {
                    src.set_property("retries", 2i32);
                }
            }
        }
        None
    });

    pipe.add(&vsrc)
        .map_err(|e| format!("Failed to add uridecodebin3: {e}"))?;

    let vqueue_weak = vqueue.downgrade();
    let pipe_weak = pipe.downgrade();
    let shared_for_pad = Arc::clone(shared);
    let audio_tx = cmd_tx.clone();
    let audio_attached = Arc::new(AtomicBool::new(false));

    vsrc.connect_pad_added(move |_src, pad| {
        let caps = pad.current_caps().or_else(|| Some(pad.query_caps(None)));
        let is_video = caps
            .as_ref()
            .and_then(|c| c.structure(0))
            .map(|s| s.name().starts_with("video/"))
            .unwrap_or(false);
        let is_audio = caps
            .as_ref()
            .and_then(|c| c.structure(0))
            .map(|s| s.name().starts_with("audio/"))
            .unwrap_or(false);

        if is_video {
            if let Some(q) = vqueue_weak.upgrade() {
                if let Some(sink_pad) = q.static_pad("sink") {
                    if !sink_pad.is_linked() {
                        if pad.link(&sink_pad).is_err() {
                            gst::element_error!(
                                q,
                                gst::StreamError::Format,
                                ("Unsupported video output format")
                            );
                        }
                    }
                }
            }
        } else if is_audio && !audio_attached.swap(true, Ordering::AcqRel) {
            if let Some(parent_pipe) = pipe_weak.upgrade() {
                attach_audio_branch(&parent_pipe, pad, &shared_for_pad);
                // Replay any volume or mute change received during branch setup.
                let _ = audio_tx.send(PipelineCmd::SyncAudio);
            }
        }
    });

    if let Some(bus) = pipe.bus() {
        let cmd_tx = cmd_tx.clone();
        bus.set_sync_handler(move |_bus, msg| {
            // Route through the actor so late messages never affect a newer URI.
            let event = match msg.view() {
                gst::MessageView::Error(err) => {
                    Some(BusEvent::Error(err.error().message().to_string()))
                }
                gst::MessageView::Eos(_) => Some(BusEvent::Eos),
                gst::MessageView::Buffering(buf) => Some(BusEvent::Buffering(buf.percent())),
                gst::MessageView::AsyncDone(_) => Some(BusEvent::AsyncDone),
                gst::MessageView::StreamsSelected(selected)
                    if !selected
                        .streams()
                        .any(|s| s.stream_type().contains(gst::StreamType::VIDEO)) =>
                {
                    Some(BusEvent::Error("No playable video track found".into()))
                }
                _ => None,
            };
            if let Some(e) = event {
                let _ = cmd_tx.send(PipelineCmd::Bus(generation, e));
            }
            gst::BusSyncReply::Drop
        });
    }

    if let Err(e) = pipe.set_state(gst::State::Playing) {
        teardown_pipeline(&mut Some(pipe), shared);
        return Err(format!("Could not start playback — {e}"));
    }

    Ok(pipe)
}

fn attach_audio_branch(pipe: &gst::Pipeline, src_pad: &gst::Pad, shared: &WorkerShared) {
    let Ok(aqueue) = gst::ElementFactory::make("queue")
        .name("aqueue")
        .property("max-size-buffers", 32u32)
        .build()
    else {
        return;
    };
    let Ok(aconv) = gst::ElementFactory::make("audioconvert").build() else {
        return;
    };
    let scaletempo = gst::ElementFactory::make("scaletempo").build().ok();
    let Ok(ares) = gst::ElementFactory::make("audioresample").build() else {
        return;
    };

    let dv = f64::from_bits(shared.volume_bits.load(Ordering::Acquire));
    let dm = shared.desired_muted.load(Ordering::Acquire);
    let Ok(vol) = gst::ElementFactory::make("volume")
        .property("volume", dv)
        .property("mute", dm)
        .build()
    else {
        return;
    };
    let sink = if std::env::var_os("VIDEO_PLAYER_TEST_SILENT").is_some() {
        "fakesink"
    } else {
        "pipewiresink"
    };
    let Ok(asink) = gst::ElementFactory::make(sink)
        .build()
        .or_else(|_| gst::ElementFactory::make("autoaudiosink").build())
    else {
        return;
    };
    // An unsynchronized sink can consume the audio queue before video pauses,
    // leaving the pipeline waiting indefinitely for another audio preroll.
    if sink == "fakesink" {
        asink.set_property("sync", true);
    }
    if asink.has_property("enable-last-sample") {
        asink.set_property("enable-last-sample", false);
    }
    if asink.has_property("client-name") {
        asink.set_property("client-name", "Video Player");
    }
    // Hint PipeWire/WirePlumber that this is Movie playback so it selects power-saving audio quantums
    // (~21ms instead of 2.6ms low-latency IRQ wakeups).
    if asink.has_property("stream-properties") {
        let props = gst::Structure::builder("props")
            .field("media.type", "Audio")
            .field("media.category", "Playback")
            .field("media.role", "Movie")
            .build();
        asink.set_property("stream-properties", props);
    }

    let mut elems: Vec<&gst::Element> = vec![&aqueue, &aconv];
    if let Some(ref st) = scaletempo {
        elems.push(st);
    }
    elems.extend([&ares, &vol, &asink]);

    if pipe.add_many(elems.iter().copied()).is_err() {
        return;
    }
    if gst::Element::link_many(elems.iter().copied()).is_err() {
        return;
    }
    for e in elems.iter().rev() {
        let _ = e.sync_state_with_parent();
    }
    if let Some(sink_pad) = aqueue.static_pad("sink") {
        if !sink_pad.is_linked() {
            let _ = src_pad.link(&sink_pad);
        }
    }
    if let Ok(mut slot) = shared.active_vol.lock() {
        *slot = Some(vol);
    }
}

fn update_caps_summary(shared: &WorkerShared) -> (u32, u32) {
    let Some(pad) = shared.video_sink.static_pad("sink") else {
        return (0, 0);
    };
    let Some(caps) = pad.current_caps() else {
        return (0, 0);
    };
    let caps_str = caps.to_string();
    let is_dmabuf = caps_str.contains("memory:DMABuf");
    let memory_path = if is_dmabuf {
        "Zero-Copy DMA-BUF".into()
    } else if caps_str.contains("memory:GLMemory") {
        "GLMemory".into()
    } else if caps_str.contains("memory:VAMemory") {
        "VAMemory".into()
    } else {
        "SystemMemory (CPU Copy)".into()
    };

    let mut resolution = "-".into();
    let mut drm_format = "-".into();
    let mut width = 0u32;
    let mut height = 0u32;
    if let Some(s) = caps.structure(0) {
        let w = s.get::<i32>("width").unwrap_or(0);
        let h = s.get::<i32>("height").unwrap_or(0);
        if w > 0 && h > 0 {
            width = w as u32;
            height = h as u32;
            resolution = format!("{w}x{h}");
        }
        if let Ok(drm_fmt) = s.get::<&str>("drm-format") {
            drm_format = drm_fmt.to_string();
        } else if let Ok(fmt) = s.get::<&str>("format") {
            drm_format = fmt.to_string();
        }
    }

    if let Ok(mut c) = shared.caps_summary.lock() {
        c.memory_path = memory_path;
        c.drm_format = drm_format;
        c.resolution = resolution;
        c.width = width;
        c.height = height;
    }
    (width, height)
}

fn find_active_decoders(bin: &gst::Pipeline) -> (String, String) {
    let mut video_dec = String::new();
    let mut audio_dec = String::new();
    let mut stack: Vec<gst::Bin> = vec![bin.clone().upcast()];

    while let Some(cur) = stack.pop() {
        let iter = cur.iterate_elements();
        for elem in iter.into_iter().flatten() {
            if let Ok(sub_bin) = elem.clone().downcast::<gst::Bin>() {
                stack.push(sub_bin);
            }
            if let Some(factory) = elem.factory() {
                let klass = factory.metadata("klass").unwrap_or("");
                let name = factory.name().to_string();
                if klass.contains("Decoder") && klass.contains("Video") {
                    video_dec = name;
                } else if klass.contains("Decoder") && klass.contains("Audio") {
                    audio_dec = name;
                }
            }
        }
    }
    (video_dec, audio_dec)
}
