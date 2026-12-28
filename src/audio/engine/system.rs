// What the audio thread asks of Windows: the devices there are, their streams, and the news of one
// that comes or goes.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, SampleFormat, StreamConfig};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::{PCWSTR, implement};

use super::filter_feed::FilterFeed;
use super::*;
use crate::audio::loopback;
use crate::journal::note;

pub(super) struct Windows {
    host: cpal::Host,
    watch: Option<Watch>,
}

impl Windows {
    pub(super) fn new() -> Windows {
        Windows {
            host: cpal::default_host(),
            watch: None,
        }
    }
}

impl System for Windows {
    fn lists(&mut self) -> Lists {
        device_lists(&self.host)
    }

    fn watch(&mut self, moved: &Arc<AtomicBool>) -> bool {
        self.watch = None;
        self.watch = Watch::start(moved).ok();
        self.watch.is_some()
    }

    fn output(&mut self, name: &str, bus: usize, sh: &Shared) -> Result<Held, String> {
        let opened = open_output(&self.host, name, bus, sh);
        noted(&format!("sortie {} « {name} »", bus + 1), opened)
    }

    fn filter(&mut self, sh: &Shared) -> Held {
        note("envoi au filtre micro : démarré");
        Box::new(FilterFeed::start(sh))
    }

    fn input(&mut self, input: &Input, at: usize, sh: &Shared) -> Result<Held, String> {
        let (name, noise) = input;
        let (fan, failed) = (sh.fan(at), sh.failed[at].clone());
        let opened = open_mic(&self.host, name, *noise, fan, failed);
        noted(&format!("micro « {name} »"), opened)
    }

    fn process(&mut self, exe: &str, held: u32) -> u32 {
        if held != 0 && loopback::is_running(exe, held) {
            return held;
        }
        // Not before it plays: of two copies of a program, the silent one would be kept. Never the
        // one that started this app: its tree holds this app's own sound.
        loopback::playing(&loopback::list(), exe).unwrap_or(0)
    }

    fn capture(&mut self, pid: u32, sh: &Shared) -> Result<Held, String> {
        let push = app_input(sh);
        let opened = loopback::start(pid, push, sh.failed[APP].clone());
        noted("appli rejouée", opened)
    }
}

fn noted<S: 'static>(what: &str, opened: Result<S, String>) -> Result<Held, String> {
    match &opened {
        Ok(_) => note(format!("{what} : ouverture réussie")),
        Err(e) => note(format!("{what} : ouverture refusée, {e}")),
    }
    opened.map(|s| Box::new(s) as Held)
}

struct Watch {
    devices: IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl Watch {
    fn start(moved: &Arc<AtomicBool>) -> windows::core::Result<Watch> {
        let client: IMMNotificationClient = Watcher(moved.clone()).into();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            devices.RegisterEndpointNotificationCallback(&client)?;
            Ok(Watch { devices, client })
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = unsafe {
            self.devices
                .UnregisterEndpointNotificationCallback(&self.client)
        };
    }
}

#[implement(IMMNotificationClient)]
struct Watcher(Arc<AtomicBool>);

impl Watcher_Impl {
    fn moved(&self) -> windows::core::Result<()> {
        self.0.store(true, Ordering::Relaxed);
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Watcher_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
        self.moved()
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        self.moved()
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        self.moved()
    }

    fn OnDefaultDeviceChanged(
        &self,
        _: EDataFlow,
        _: ERole,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        self.moved()
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

fn device_name(d: &cpal::Device) -> Option<String> {
    d.description().ok().map(|x| x.name().to_string())
}

fn device_lists(host: &cpal::Host) -> Lists {
    let names = |devices: Option<Vec<cpal::Device>>| {
        devices
            .unwrap_or_default()
            .iter()
            .filter_map(device_name)
            .collect::<Vec<_>>()
    };
    let (cables_in, inputs) = names(host.input_devices().ok().map(Iterator::collect))
        .into_iter()
        .partition(|n| is_cable_capture(n));
    Lists {
        outputs: names(host.output_devices().ok().map(Iterator::collect)),
        inputs,
        cables_in,
        default_out: host
            .default_output_device()
            .as_ref()
            .and_then(device_name)
            .unwrap_or_default(),
        default_in: host
            .default_input_device()
            .as_ref()
            .and_then(device_name)
            .unwrap_or_default(),
    }
}

fn find_device(
    devices: Result<impl Iterator<Item = cpal::Device>, cpal::Error>,
    name: &str,
) -> Result<cpal::Device, String> {
    if name.is_empty() {
        return Err("aucun périphérique".into());
    }
    devices
        .map_err(|e| e.to_string())?
        .find(|d| device_name(d).as_deref() == Some(name))
        .ok_or_else(|| format!("« {name} » introuvable"))
}

fn open_output(
    host: &cpal::Host,
    name: &str,
    bus: usize,
    sh: &Shared,
) -> Result<cpal::Stream, String> {
    let device = find_device(host.output_devices(), name)?;
    let make = |config: StreamConfig| {
        let mut dsp = BusDsp::new(bus, config.sample_rate, sh, true);
        let channels = usize::from(config.channels);
        let failed = sh.failed[bus].clone();
        device.build_output_stream::<f32, _, _>(
            config,
            {
                let failed = failed.clone();
                // A panic would silently kill the output: silence instead, and the stream is rebuilt.
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    if catch_unwind(AssertUnwindSafe(|| dsp.render(data, channels))).is_err() {
                        data.fill(0.0);
                        failed.store(true, Ordering::Relaxed);
                    }
                }
            },
            move |err| {
                note(format!("sortie {} : {err}", bus + 1));
                failed.store(true, Ordering::Relaxed);
            },
            None,
        )
    };
    // Windows converts 48 kHz stereo to whatever the device runs at; the device's own format
    // is the fallback.
    let stream = make(StreamConfig {
        channels: 2,
        sample_rate: RATE,
        buffer_size: BufferSize::Default,
    })
    .or_else(|_| {
        let d = device.default_output_config()?;
        make(StreamConfig {
            channels: d.channels(),
            sample_rate: d.sample_rate(),
            buffer_size: BufferSize::Default,
        })
    })
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn open_mic(
    host: &cpal::Host,
    name: &str,
    noise_suppression: Option<u8>,
    fan: &Arc<Fan>,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream, String> {
    let device = find_device(host.input_devices(), name)?;
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    let channels = usize::from(config.channels());
    let mut mic = MicInput::new(
        config.sample_rate(),
        channels,
        noise_suppression,
        fan.clone(),
    );
    let on_error = move |err| {
        note(format!("micro : {err}"));
        failed.store(true, Ordering::Relaxed);
    };
    let stream = match config.sample_format() {
        SampleFormat::F32 => device.build_input_stream::<f32, _, _>(
            config.config(),
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                let _ = catch_unwind(AssertUnwindSafe(|| mic.push(data)));
            },
            on_error,
            None,
        ),
        SampleFormat::I16 => {
            let mut buf = Vec::new();
            device.build_input_stream::<i16, _, _>(
                config.config(),
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    buf.clear();
                    buf.extend(data.iter().map(|&s| f32::from(s) / 32768.0));
                    let _ = catch_unwind(AssertUnwindSafe(|| mic.push(&buf)));
                },
                on_error,
                None,
            )
        }
        other => return Err(format!("format {other:?} non pris en charge")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}
