// Text that the app shows or compares: titles, search keys, durations and versions.

pub fn title_from_path(p: &str) -> String {
    let base = p.rsplit(['\\', '/']).next().unwrap_or("");
    match base.rfind('.') {
        Some(i) if i + 1 < base.len() => base[..i].to_string(),
        _ => base.to_string(),
    }
}

/// "kirby-falling-meme-scream-made-with-Voicemod" -> "kirby falling meme scream"
pub fn clean_title(raw: &str) -> String {
    let original = raw.trim();
    let mut t = original;
    // [-_ ]*made[-_ ]with[-_ ]voicemod at the end, any case.
    let lower = t.to_lowercase();
    if lower.len() == t.len() {
        for sep1 in ['-', '_', ' '] {
            for sep2 in ['-', '_', ' '] {
                let suffix = format!("made{sep1}with{sep2}voicemod");
                if lower.ends_with(&suffix) {
                    t = t[..t.len() - suffix.len()].trim_end_matches(['-', '_', ' ']);
                }
            }
        }
    }
    let mut t = t.trim().to_string();
    if !t.chars().any(char::is_whitespace) {
        t = t
            .split(['-', '_'])
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
    }
    if t.is_empty() {
        original.to_string()
    } else {
        t
    }
}

fn fold_accent(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        _ => c,
    }
}

/// Case- and accent-insensitive form used by the search box ("Même" matches "meme").
pub fn search_key(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(fold_accent)
        .collect()
}

pub fn format_time(sec: f64) -> String {
    let s = if sec.is_finite() && sec > 0.0 {
        sec.floor() as u64
    } else {
        0
    };
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn parse_duration(text: &str) -> Option<f64> {
    text.split(':').try_fold(0.0, |acc, p| {
        p.trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| acc * 60.0 + n)
    })
}

// ---------- Updates ----------

fn version_numbers(v: &str) -> Option<Vec<u64>> {
    v.trim_start_matches('v')
        .split('.')
        .map(|n| n.parse().ok())
        .collect()
}

/// Whether `saved` ("0.12.3") is a later feature release than `current` ("0.11.7"): the first
/// two numbers only, for the third is a build number.
pub fn is_newer_minor(saved: &str, current: &str) -> bool {
    match (version_numbers(saved), version_numbers(release_of(current))) {
        (Some(s), Some(c)) if s.len() >= 2 && c.len() >= 2 => s[..2] > c[..2],
        _ => false,
    }
}

pub fn release_of(version: &str) -> &str {
    match version.split_once("-beta.") {
        Some((release, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => release,
        _ => version,
    }
}

/// Whether the release `latest` ("v0.2.14") is newer than the running `current` ("0.2.13").
/// Anything but dotted numbers is never newer.
pub fn is_newer(latest: &str, current: &str) -> bool {
    let release = release_of(current);
    match (version_numbers(latest), version_numbers(release)) {
        (Some(l), Some(c)) => l > c || (l == c && release != current),
        _ => false,
    }
}

/// Programs whose exe is not what they are called.
const NAMES: [(&str, &str); 6] = [
    ("ms-teams", "Teams"),
    ("msedge", "Edge"),
    ("msedgewebview2", "Edge WebView2"),
    ("obs64", "OBS Studio"),
    ("steamwebhelper", "Steam"),
    ("vlc", "VLC"),
];

/// "chrome.exe" -> "Chrome", "ms-teams.exe" -> "Teams".
pub fn app_label(exe: &str) -> String {
    let stem = match exe.len().checked_sub(4).and_then(|i| exe.get(i..)) {
        Some(ext) if ext.eq_ignore_ascii_case(".exe") => &exe[..exe.len() - 4],
        _ => exe,
    };
    if let Some((_, name)) = NAMES.iter().find(|(s, _)| s.eq_ignore_ascii_case(stem)) {
        return (*name).to_string();
    }
    let mut chars = stem.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
