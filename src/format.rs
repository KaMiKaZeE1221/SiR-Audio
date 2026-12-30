//! The quality Windows sees on one of our sound devices, and a USB device that
//! offers exactly that. The library underneath only knows 24-bit samples in
//! 32-bit places; the other sizes are made from those on their way through.
use serde::{Deserialize, Serialize};
use usbip_audio::uac2::{Uac2Device, Uac2Streams};
use usbip_audio::{IsoEndpoint, IsoTiming, Notifier, Setup, Speed, UsbDevice};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(default)]
pub struct Format {
    pub bits: u8,
    pub rate: u32,
}

impl Default for Format {
    fn default() -> Self {
        Self { bits: 24, rate: 48_000 }
    }
}

impl Format {
    pub const BITS: [u8; 3] = [16, 24, 32];
    pub const RATES: [u32; 4] = [44_100, 48_000, 96_000, 192_000];
    /// Only for microphones: what phones and speech programs use.
    pub const SPEECH: u32 = 16_000;

    /// What there is to choose from.
    pub fn rates(records: bool) -> impl Iterator<Item = u32> {
        records.then_some(Self::SPEECH).into_iter().chain(Self::RATES)
    }

    /// Anything that isn't on offer becomes the usual.
    pub fn valid(self, records: bool) -> Self {
        let usual = Self::default();
        Self {
            bits: if Self::BITS.contains(&self.bits) { self.bits } else { usual.bits },
            rate: if Self::rates(records).any(|r| r == self.rate) { self.rate } else { usual.rate },
        }
    }

    pub fn rate_name(rate: u32) -> String {
        if rate % 1000 == 0 { format!("{} kHz", rate / 1000) } else { format!("{:.1} kHz", rate as f32 / 1000.0) }
    }

    pub fn name(self) -> String {
        format!("{}-bit, {}", self.bits, Self::rate_name(self.rate))
    }
}

/// `Uac2Device` with samples of another size. Same names, same serial number:
/// Windows keeps treating it as the device it knows.
pub struct Shaped<S: Uac2Streams> {
    inner: Uac2Device<S>,
    bits: u8,
    /// For the log.
    name: String,
}

/// USB descriptors, by their type.
const ENDPOINT: u8 = 5;
const CLASS_INTERFACE: u8 = 0x24;
const FORMAT_TYPE: u8 = 2;

impl<S: Uac2Streams> Shaped<S> {
    pub fn new(inner: Uac2Device<S>, bits: u8, name: &str) -> Self {
        Self { inner, bits, name: name.into() }
    }

    fn narrow(&self) -> bool {
        self.bits == 16
    }
}

impl<S: Uac2Streams> UsbDevice for Shaped<S> {
    fn speed(&self) -> Speed {
        self.inner.speed()
    }

    fn device_descriptor(&self) -> Vec<u8> {
        self.inner.device_descriptor()
    }

    fn configuration_descriptor(&self) -> Vec<u8> {
        let mut all = self.inner.configuration_descriptor();
        let mut at = 0;
        // In the part about streams, the only one with a format.
        let mut streaming = false;
        while at + 2 < all.len() && all[at] > 2 {
            let len = all[at] as usize;
            let d = &mut all[at..at + len];
            match d[1] {
                4 => streaming = d[6] == 2,
                // [6, 0x24, 2, type I, bytes per sample, bits in use]
                CLASS_INTERFACE if streaming && d[2] == FORMAT_TYPE => (d[4], d[5]) = (if self.bits == 16 { 2 } else { 4 }, self.bits),
                // Isochronous. One packet each: at most 192 bytes at 192 kHz.
                ENDPOINT if self.bits == 16 && d[3] & 3 == 1 => {
                    let bytes = u16::from_le_bytes([d[4], d[5]]) / 2;
                    d[4..6].copy_from_slice(&bytes.to_le_bytes());
                }
                _ => {}
            }
            at += len;
        }
        all
    }

    fn control(&self, setup: Setup, data: &[u8]) -> Result<Vec<u8>, i32> {
        // GET_DESCRIPTOR of the configuration: ours, not the one inside.
        if (setup.request_type, setup.request, setup.value >> 8) == (0x80, 6, 2) {
            let mut d = self.configuration_descriptor();
            d.truncate(setup.length as usize);
            return Ok(d);
        }
        let start = std::time::Instant::now();
        let answer = self.inner.control(setup, data);
        let took = start.elapsed().as_millis();
        if answer.is_err() || took > 100 {
            detail!("USB: {} {} a request after {took} ms: {:02x} {:02x} {:04x} {:04x} {}", self.name, if answer.is_ok() { "answered" } else { "refused" }, setup.request_type, setup.request, setup.value, setup.index, setup.length);
        }
        answer
    }

    fn iso_endpoint(&self, address: u8) -> Option<IsoEndpoint> {
        self.inner.iso_endpoint(address)
    }

    fn iso_out(&self, address: u8, timing: IsoTiming, packets: &[&[u8]]) {
        if !self.narrow() {
            return self.inner.iso_out(address, timing, packets);
        }
        let total: usize = packets.iter().map(|p| p.len() / 2 * 4).sum();
        let mut wide = Vec::with_capacity(total);
        let mut ends = Vec::with_capacity(packets.len());
        for p in packets {
            for s in p.chunks_exact(2) {
                wide.extend([0, 0, s[0], s[1]]);
            }
            ends.push(wide.len());
        }
        let mut start = 0;
        let parts: Vec<&[u8]> = ends.into_iter().map(|end| &wide[std::mem::replace(&mut start, end)..end]).collect();
        self.inner.iso_out(address, timing, &parts);
    }

    fn iso_in(&self, address: u8, timing: IsoTiming, capacity: &[usize], data: &mut Vec<u8>) -> Vec<usize> {
        if !self.narrow() {
            return self.inner.iso_in(address, timing, capacity, data);
        }
        let double: Vec<usize> = capacity.iter().map(|c| c * 2).collect();
        let mut wide = Vec::with_capacity(double.iter().sum());
        let lengths = self.inner.iso_in(address, timing, &double, &mut wide);
        data.extend(wide.chunks_exact(4).flat_map(|s| [s[2], s[3]]));
        lengths.into_iter().map(|l| l / 2).collect()
    }

    fn interrupt_endpoint(&self, address: u8) -> Option<Notifier> {
        self.inner.interrupt_endpoint(address)
    }

    fn interrupt_in(&self, address: u8, capacity: usize) -> Option<Vec<u8>> {
        self.inner.interrupt_in(address, capacity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use usbip_audio::uac2::Uac2Config;

    struct Nothing;

    impl Uac2Streams for Nothing {
        fn playback(&self, _: u64, _: &[i32]) {}
        fn capture(&self, _: u64, _: &mut [i32]) {}
    }

    fn device(rate: u32, playback: u16) -> Uac2Device<Nothing> {
        Uac2Device::new(Uac2Config {
            vendor_id: 1,
            product_id: 2,
            bcd_device: 0x0100,
            manufacturer: "A".into(),
            product: "B".into(),
            serial: "C".into(),
            sample_rate: rate,
            playback_channels: playback,
            capture_channels: 2 - playback,
            playback_name: None,
            capture_name: None,
            capture_connector: false,
            playback_volume: false,
        }, Nothing).unwrap()
    }

    /// Until someone chooses otherwise, Windows gets exactly what 0.8.0 told it.
    #[test]
    fn the_usual_format_is_described_as_before() {
        for playback in [0, 2] {
            let plain = device(48_000, playback).configuration_descriptor();
            let ours = Shaped::new(device(48_000, playback), 24, "");
            assert_eq!(ours.configuration_descriptor(), plain);
            let ask = |length| Setup { request_type: 0x80, request: 6, value: 0x200, index: 0, length };
            assert_eq!(ours.control(ask(9), &[]).unwrap(), plain[..9]);
            assert_eq!(ours.control(ask(999), &[]).unwrap(), plain);
            let small = Shaped::new(device(48_000, playback), 16, "").configuration_descriptor();
            assert_eq!(small.len(), plain.len());
            assert_eq!(small.iter().zip(&plain).filter(|(a, b)| a != b).count(), 3, "sample size, bits and packet size");
        }
    }

    #[test]
    fn only_what_is_on_offer_is_kept() {
        assert_eq!(Format { bits: 20, rate: 12 }.valid(true), Format::default());
        assert_eq!(Format { bits: 16, rate: 16_000 }.valid(false), Format { bits: 16, rate: 48_000 });
        assert_eq!(Format { bits: 32, rate: 16_000 }.valid(true), Format { bits: 32, rate: 16_000 });
        assert_eq!(Format { bits: 16, rate: 44_100 }.name(), "16-bit, 44.1 kHz");
    }
}
