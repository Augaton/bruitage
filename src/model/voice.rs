use serde::{Serialize, Serializer};
use serde_json::Value;

#[derive(Clone, Copy)]
struct Fx {
    pitch: f32,
    vibrato_hz: f32,
    vibrato: f32,
    second_pitch: f32,
    second: f32,
    low_cut: f32,
    high_cut: f32,
    ring_hz: f32,
    ring: f32,
    crush: f32,
    drive: f32,
    delay_ms: f32,
    feedback: f32,
    delay: f32,
    gain: f32,
}

const DRY: Fx = Fx {
    pitch: 0.0,
    vibrato_hz: 0.0,
    vibrato: 0.0,
    second_pitch: 0.0,
    second: 0.0,
    low_cut: 0.0,
    high_cut: 0.0,
    ring_hz: 0.0,
    ring: 0.0,
    crush: 0.0,
    drive: 0.0,
    delay_ms: 0.0,
    feedback: 0.0,
    delay: 0.0,
    gain: 1.0,
};

pub const PARAMS: usize = 16;

impl Fx {
    fn values(&self) -> [(f32, f32); PARAMS] {
        [
            (self.pitch + 16.0, 8.0),
            (self.vibrato_hz, 10.0),
            (self.vibrato, 50.0),
            (self.second_pitch + 16.0, 8.0),
            (self.second, 255.0),
            (self.low_cut, 0.1),
            (self.high_cut, 0.02),
            (self.ring_hz, 0.5),
            (self.ring, 255.0),
            (self.crush, 10.0),
            (self.drive, 16.0),
            (self.delay_ms, 0.8),
            (self.feedback, 255.0),
            (self.delay, 255.0),
            (self.gain, 64.0),
            (0.0, 1.0),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceGroup {
    Characters,
    Devices,
    Places,
}

impl VoiceGroup {
    pub const ALL: [VoiceGroup; 3] = [
        VoiceGroup::Characters,
        VoiceGroup::Devices,
        VoiceGroup::Places,
    ];

    pub fn label(self) -> &'static str {
        match self {
            VoiceGroup::Characters => "Personnages",
            VoiceGroup::Devices => "Appareils",
            VoiceGroup::Places => "Lieux",
        }
    }
}

struct Style {
    key: &'static str,
    label: &'static str,
    group: VoiceGroup,
    soft: Fx,
    strong: Fx,
}

const fn style(
    key: &'static str,
    label: &'static str,
    group: VoiceGroup,
    soft: Fx,
    strong: Fx,
) -> Style {
    Style {
        key,
        label,
        group,
        soft,
        strong,
    }
}

use VoiceGroup::{Characters, Devices, Places};

const STYLES: [Style; 20] = [
    style(
        "deep",
        "Grave",
        Characters,
        Fx { pitch: -2.0, ..DRY },
        Fx { pitch: -8.0, ..DRY },
    ),
    style(
        "high",
        "Aiguë",
        Characters,
        Fx { pitch: 2.0, ..DRY },
        Fx { pitch: 10.0, ..DRY },
    ),
    style(
        "robot",
        "Robot",
        Characters,
        Fx {
            ring_hz: 60.0,
            ring: 0.35,
            delay_ms: 8.0,
            feedback: 0.3,
            delay: 0.3,
            gain: 1.3,
            ..DRY
        },
        Fx {
            ring_hz: 60.0,
            ring: 1.0,
            delay_ms: 8.0,
            feedback: 0.6,
            delay: 0.6,
            gain: 0.85,
            ..DRY
        },
    ),
    style(
        "monster",
        "Monstre",
        Characters,
        Fx {
            pitch: -5.0,
            drive: 1.0,
            ..DRY
        },
        Fx {
            pitch: -12.0,
            drive: 5.0,
            gain: 1.15,
            ..DRY
        },
    ),
    style(
        "giant",
        "Géant",
        Characters,
        Fx {
            pitch: -4.0,
            high_cut: 6000.0,
            delay_ms: 60.0,
            feedback: 0.1,
            delay: 0.15,
            ..DRY
        },
        Fx {
            pitch: -10.0,
            high_cut: 3500.0,
            delay_ms: 60.0,
            feedback: 0.3,
            delay: 0.35,
            gain: 0.95,
            ..DRY
        },
    ),
    style(
        "demon",
        "Démon",
        Characters,
        Fx {
            pitch: -3.0,
            second_pitch: -8.0,
            second: 0.5,
            drive: 1.0,
            gain: 0.9,
            ..DRY
        },
        Fx {
            pitch: -6.0,
            second_pitch: -12.0,
            second: 1.0,
            drive: 6.0,
            delay_ms: 90.0,
            feedback: 0.3,
            delay: 0.2,
            gain: 0.85,
            ..DRY
        },
    ),
    style(
        "ghost",
        "Fantôme",
        Characters,
        Fx {
            pitch: 1.0,
            vibrato_hz: 5.0,
            vibrato: 0.2,
            low_cut: 200.0,
            delay_ms: 180.0,
            feedback: 0.3,
            delay: 0.3,
            ..DRY
        },
        Fx {
            pitch: 4.0,
            vibrato_hz: 5.0,
            vibrato: 0.9,
            low_cut: 400.0,
            delay_ms: 180.0,
            feedback: 0.65,
            delay: 0.6,
            gain: 0.9,
            ..DRY
        },
    ),
    style(
        "alien",
        "Extraterrestre",
        Characters,
        Fx {
            pitch: 3.0,
            ring_hz: 90.0,
            ring: 0.15,
            vibrato_hz: 7.0,
            vibrato: 0.2,
            gain: 1.15,
            ..DRY
        },
        Fx {
            pitch: 7.0,
            ring_hz: 140.0,
            ring: 0.6,
            vibrato_hz: 7.0,
            vibrato: 1.0,
            gain: 1.4,
            ..DRY
        },
    ),
    style(
        "insect",
        "Insecte",
        Characters,
        Fx {
            pitch: 5.0,
            ring_hz: 180.0,
            ring: 0.3,
            low_cut: 300.0,
            gain: 1.45,
            ..DRY
        },
        Fx {
            pitch: 9.0,
            ring_hz: 260.0,
            ring: 0.9,
            low_cut: 600.0,
            gain: 1.25,
            ..DRY
        },
    ),
    style(
        "cyborg",
        "Cyborg",
        Characters,
        Fx {
            pitch: -1.0,
            second_pitch: -5.0,
            second: 0.4,
            delay_ms: 12.0,
            feedback: 0.3,
            delay: 0.3,
            gain: 0.85,
            ..DRY
        },
        Fx {
            pitch: -3.0,
            second_pitch: -10.0,
            second: 0.8,
            ring_hz: 36.0,
            ring: 0.4,
            delay_ms: 12.0,
            feedback: 0.65,
            delay: 0.6,
            gain: 0.85,
            ..DRY
        },
    ),
    style(
        "mask",
        "Masque",
        Characters,
        Fx {
            pitch: -2.0,
            high_cut: 3500.0,
            delay_ms: 10.0,
            feedback: 0.15,
            delay: 0.2,
            ..DRY
        },
        Fx {
            pitch: -6.0,
            high_cut: 2200.0,
            delay_ms: 10.0,
            feedback: 0.45,
            delay: 0.5,
            drive: 1.0,
            gain: 0.85,
            ..DRY
        },
    ),
    style(
        "duo",
        "Duo",
        Characters,
        Fx {
            second_pitch: -3.0,
            second: 0.4,
            gain: 0.95,
            ..DRY
        },
        Fx {
            second_pitch: -7.0,
            second: 1.0,
            gain: 0.7,
            ..DRY
        },
    ),
    style(
        "radio",
        "Radio",
        Devices,
        Fx {
            low_cut: 300.0,
            high_cut: 4000.0,
            drive: 1.0,
            gain: 1.1,
            ..DRY
        },
        Fx {
            low_cut: 500.0,
            high_cut: 2800.0,
            drive: 9.0,
            gain: 1.45,
            ..DRY
        },
    ),
    style(
        "megaphone",
        "Mégaphone",
        Devices,
        Fx {
            low_cut: 400.0,
            high_cut: 4500.0,
            drive: 4.0,
            delay_ms: 90.0,
            feedback: 0.05,
            delay: 0.1,
            gain: 1.15,
            ..DRY
        },
        Fx {
            low_cut: 700.0,
            high_cut: 3500.0,
            drive: 14.0,
            delay_ms: 90.0,
            feedback: 0.2,
            delay: 0.3,
            gain: 1.6,
            ..DRY
        },
    ),
    style(
        "walkie",
        "Talkie-walkie",
        Devices,
        Fx {
            low_cut: 500.0,
            high_cut: 3000.0,
            drive: 3.0,
            crush: 2.0,
            gain: 1.25,
            ..DRY
        },
        Fx {
            low_cut: 800.0,
            high_cut: 2200.0,
            drive: 12.0,
            crush: 10.0,
            gain: 2.0,
            ..DRY
        },
    ),
    style(
        "console",
        "Console rétro",
        Devices,
        Fx {
            crush: 4.0,
            drive: 1.0,
            high_cut: 8000.0,
            gain: 1.05,
            ..DRY
        },
        Fx {
            crush: 18.0,
            drive: 4.0,
            high_cut: 5000.0,
            gain: 1.15,
            ..DRY
        },
    ),
    style(
        "tape",
        "Cassette usée",
        Devices,
        Fx {
            vibrato_hz: 0.8,
            vibrato: 0.2,
            high_cut: 6000.0,
            drive: 1.0,
            ..DRY
        },
        Fx {
            vibrato_hz: 1.4,
            vibrato: 1.2,
            high_cut: 3000.0,
            low_cut: 200.0,
            drive: 3.0,
            gain: 1.1,
            ..DRY
        },
    ),
    style(
        "echo",
        "Écho",
        Places,
        Fx {
            delay_ms: 250.0,
            feedback: 0.2,
            delay: 0.3,
            gain: 0.95,
            ..DRY
        },
        Fx {
            delay_ms: 250.0,
            feedback: 0.6,
            delay: 0.7,
            gain: 0.75,
            ..DRY
        },
    ),
    style(
        "cave",
        "Grotte",
        Places,
        Fx {
            delay_ms: 110.0,
            feedback: 0.35,
            delay: 0.3,
            high_cut: 7000.0,
            gain: 0.95,
            ..DRY
        },
        Fx {
            delay_ms: 140.0,
            feedback: 0.75,
            delay: 0.7,
            high_cut: 4500.0,
            gain: 0.7,
            ..DRY
        },
    ),
    style(
        "water",
        "Sous l’eau",
        Places,
        Fx {
            high_cut: 1500.0,
            vibrato_hz: 2.0,
            vibrato: 0.3,
            gain: 1.2,
            ..DRY
        },
        Fx {
            high_cut: 500.0,
            vibrato_hz: 2.6,
            vibrato: 1.2,
            gain: 2.0,
            ..DRY
        },
    ),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VoiceEffect(u8);

impl VoiceEffect {
    pub fn all() -> impl Iterator<Item = VoiceEffect> {
        (0..STYLES.len() as u8).map(VoiceEffect)
    }

    pub fn from_key(key: &str) -> Option<VoiceEffect> {
        VoiceEffect::all().find(|e| e.style().key == key)
    }

    pub(super) fn parse(v: &Value) -> Option<VoiceEffect> {
        VoiceEffect::from_key(v.as_str()?)
    }

    fn style(self) -> &'static Style {
        &STYLES[usize::from(self.0)]
    }

    pub fn label(self) -> &'static str {
        self.style().label
    }

    pub fn group(self) -> VoiceGroup {
        self.style().group
    }

    pub fn code(self) -> u32 {
        u32::from(self.0) + 1
    }

    pub fn delays_voice(self) -> bool {
        let fx = &self.style().strong;
        fx.pitch != 0.0 || fx.vibrato != 0.0
    }

    pub fn params(self, amount: u8) -> [u8; PARAMS] {
        let t = f32::from(amount.min(100)) / 100.0;
        let (soft, strong) = (self.style().soft.values(), self.style().strong.values());
        std::array::from_fn(|i| {
            let ((a, scale), (b, _)) = (soft[i], strong[i]);
            ((a + (b - a) * t) * scale).round() as u8
        })
    }
}

impl Serialize for VoiceEffect {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.style().key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_has_its_own_key_and_name() {
        for a in VoiceEffect::all() {
            assert_eq!(VoiceEffect::from_key(a.style().key), Some(a));
            assert!(VoiceEffect::all().all(|b| a == b || a.label() != b.label()));
        }
        assert_eq!(VoiceEffect::from_key("alien2"), None);
        for group in VoiceGroup::ALL {
            assert!(VoiceEffect::all().any(|e| e.group() == group));
        }
    }

    #[test]
    fn every_parameter_fits_in_its_byte() {
        for s in &STYLES {
            for fx in [&s.soft, &s.strong] {
                for (i, (value, scale)) in fx.values().into_iter().enumerate() {
                    assert!((0.0..=255.0).contains(&(value * scale)), "{} {i}", s.key);
                }
                assert!(fx.pitch.abs() + fx.vibrato <= 12.0, "{}", s.key);
                assert!(fx.pitch + fx.vibrato <= 10.0, "{}", s.key);
                assert!(fx.feedback <= 0.8, "{}", s.key);
            }
        }
    }

    #[test]
    fn the_filter_reads_the_same_scales() {
        let header = include_str!("../../native/voicefx.h");
        let scales = header.split("kFxScale[FX_PARAMS] = {").nth(1).unwrap();
        let scales = scales.split('}').next().unwrap().split(',');
        let theirs: Vec<f32> = scales
            .map(|x| x.trim().trim_end_matches('f').parse().unwrap())
            .collect();
        let ours = DRY.values().map(|(_, scale)| scale);
        assert_eq!(theirs, ours);
    }

    #[test]
    fn the_amount_goes_from_soft_to_strong() {
        let deep = VoiceEffect::from_key("deep").unwrap();
        assert_eq!(deep.params(0)[0], ((16.0 - 2.0) * 8.0) as u8);
        assert_eq!(deep.params(100)[0], ((16.0 - 8.0) * 8.0) as u8);
        assert_eq!(deep.params(200), deep.params(100));
    }
}
