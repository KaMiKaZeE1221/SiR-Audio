//! Thin wrappers over WASAPI shared-mode streams: 48 kHz stereo f32 everywhere.
use std::collections::VecDeque;
use wasapi::*;

pub const RATE: usize = 48_000;
pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn format() -> WaveFormat {
    WaveFormat::new(32, 32, SampleType::Float, RATE, 2, None)
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
}

pub fn list_devices(capture: bool) -> Res<Vec<DeviceInfo>> {
    let dir = if capture { Direction::Capture } else { Direction::Render };
    let en = DeviceEnumerator::new()?;
    let mut out = Vec::new();
    for d in &super::devices::timed("listing all devices", || en.get_device_collection(dir))? {
        let d = d?;
        out.push(DeviceInfo { id: d.get_id()?, name: d.get_friendlyname().unwrap_or_else(|_| "Unknown device".into()) });
    }
    Ok(out)
}

pub fn name_of(id: &str) -> Option<String> {
    DeviceEnumerator::new().ok()?.get_device(id).ok()?.get_friendlyname().ok()
}

fn device(id: Option<&str>, dir: Direction) -> Res<Device> {
    let en = DeviceEnumerator::new()?;
    Ok(match id {
        Some(id) => en.get_device(id)?,
        None => en.get_default_device(dir)?,
    })
}

pub struct Capture {
    client: AudioClient,
    cap: AudioCaptureClient,
    event: Handle,
    bytes: VecDeque<u8>,
}

impl Capture {
    fn finish(mut client: AudioClient) -> Res<Self> {
        let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 };
        client.initialize_client(&format(), Direction::Capture, mode, None)?;
        let event = client.set_get_eventhandle()?;
        let cap = client.get_audiocaptureclient()?;
        client.start_stream()?;
        Ok(Self { client, cap, event, bytes: VecDeque::new() })
    }

    /// What one process (and its children) is playing.
    pub fn process(pid: u32) -> Res<Self> {
        Self::finish(AudioClient::new_application_loopback_client(pid, true).join()?)
    }

    pub fn input(id: Option<&str>) -> Res<Self> {
        Self::finish(device(id, Direction::Capture)?.get_iaudioclient()?)
    }

    /// Wait for audio and append interleaved stereo. A timeout is not an error:
    /// loopback streams simply go quiet when nothing plays.
    pub fn read(&mut self, out: &mut Vec<f32>, timeout_ms: u32) -> Res<()> {
        let _ = self.event.wait_for_event(timeout_ms);
        while self.cap.get_next_packet_size()?.unwrap_or(0) > 0 {
            let info = self.cap.read_from_device_to_deque(&mut self.bytes)?;
            let start = out.len();
            let raw = self.bytes.make_contiguous();
            out.extend(raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
            self.bytes.clear();
            if info.flags.silent {
                out[start..].fill(0.0);
            }
        }
        Ok(())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.client.stop_stream();
    }
}

pub struct Render {
    client: AudioClient,
    ren: AudioRenderClient,
    event: Handle,
    bytes: Vec<u8>,
}

impl Render {
    pub fn new(id: Option<&str>) -> Res<Self> {
        Self::start(device(id, Direction::Render)?.get_iaudioclient()?)
    }

    /// Follows the default device by itself, as most modern apps do.
    pub fn following_default() -> Res<Self> {
        Self::start(AudioClient::new_default_device_client(Direction::Render).join()?)
    }

    fn start(mut client: AudioClient) -> Res<Self> {
        let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 200_000 };
        client.initialize_client(&format(), Direction::Render, mode, None)?;
        let event = client.set_get_eventhandle()?;
        let ren = client.get_audiorenderclient()?;
        let frames = client.get_available_space_in_frames()? as usize;
        ren.write_to_device(&vec![0u8; frames * 8], None)?;
        client.start_stream()?;
        Ok(Self { client, ren, event, bytes: Vec::new() })
    }

    /// Wait until the device wants audio; returns how many frames to provide.
    pub fn wait(&self) -> Res<usize> {
        self.event.wait_for_event(1000)?;
        Ok(self.client.get_available_space_in_frames()? as usize)
    }

    pub fn write(&mut self, interleaved: &[f32]) -> Res<()> {
        if interleaved.is_empty() {
            return Ok(());
        }
        self.bytes.clear();
        self.bytes.extend(interleaved.iter().flat_map(|s| s.to_le_bytes()));
        Ok(self.ren.write_to_device(&self.bytes, None)?)
    }
}

impl Drop for Render {
    fn drop(&mut self) {
        let _ = self.client.stop_stream();
    }
}
