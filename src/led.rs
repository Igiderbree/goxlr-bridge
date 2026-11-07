//! GoXLR lighting and scribble strips: colour map, button states and 128x64 bitmaps.
//!
//! Formats follow goxlr-utility (MIT, (c) 2022-2024 Craig McLure, Nathan Adams):
//! - colour map: 520 bytes for firmware >= 1.3.40, 4 bytes per colour, start offsets per target
//!   (`usb/src/colouring.rs`); byte order per colour is blue, green, red, 0 (assumed from
//!   `Colour::to_reverse_bytes`, to be checked visually),
//! - button states: 24 bytes in button-bit order (`Colour1=1, Colour2=0, DimmedColour1=2, DimmedColour2=4, Flashing=3`),
//! - scribble: 1024 bytes = 8 pages x 128 columns, bit 0 = top pixel of an 8-pixel band
//!   (`scribbles/src/lib.rs`). A lit pixel is a 1 bit (the utility's inverted branch), i.e.
//!   light text on a dark strip.

use crate::engine::{LedView, SlotView};
use anyhow::{bail, Result};

pub const COLOUR_MAP_LEN: usize = 520;
pub const SCRIBBLE_LEN: usize = 1024;

const STATE_COLOUR1: u8 = 0x01;
const STATE_DIMMED1: u8 = 0x02;
const STATE_FLASHING: u8 = 0x03;

/// (target name, start index in 4-byte units) for the 1.3.40+ layout; two colours per button.
const BUTTON_STARTS: [(&str, usize); 24] = [
    ("Fader1Mute", 12), ("Fader2Mute", 14), ("Fader3Mute", 16), ("Fader4Mute", 18),
    ("Bleep", 126), ("MicrophoneMute", 128),
    ("EffectSelect1", 77), ("EffectSelect2", 79), ("EffectSelect3", 81),
    ("EffectSelect4", 83), ("EffectSelect5", 85), ("EffectSelect6", 87),
    ("EffectFx", 124), ("EffectMegaphone", 118), ("EffectRobot", 120), ("EffectHardTune", 122),
    ("SamplerSelectA", 102), ("SamplerSelectB", 104), ("SamplerSelectC", 106),
    ("SamplerTopLeft", 110), ("SamplerTopRight", 112), ("SamplerBottomLeft", 116),
    ("SamplerBottomRight", 114), ("SamplerClear", 108),
];
const SCRIBBLE_STARTS: [usize; 4] = [0, 2, 4, 6];
const FADE_METER_STARTS: [usize; 4] = [20, 34, 48, 62];
const ENCODER_STARTS: [usize; 4] = [89, 92, 95, 98]; // 3 colours each
const ENCODER_LIGHTS: [&str; 4] = ["EncoderPitch", "EncoderGender", "EncoderReverb", "EncoderEcho"];
const LOGO: usize = 10;
const INTERNAL_LIGHT: usize = 8;

pub fn parse_colour(s: &str) -> Result<[u8; 3]> {
    let h = s.strip_prefix('#').unwrap_or(s);
    if h.len() != 6 {
        bail!("colour `{s}` is not #RRGGBB");
    }
    let v = u32::from_str_radix(h, 16)?;
    Ok([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

fn scale(c: [u8; 3], brightness: u8) -> [u8; 3] {
    let f = brightness.min(100) as u32;
    [(c[0] as u32 * f / 100) as u8, (c[1] as u32 * f / 100) as u8, (c[2] as u32 * f / 100) as u8]
}

fn put(map: &mut [u8], entry: usize, rgb: [u8; 3]) {
    let at = entry * 4;
    map[at..at + 4].copy_from_slice(&[rgb[2], rgb[1], rgb[0], 0x00]);
}

/// Colour map for the given lighting plan (states: see `states_in_bit_order`).
pub fn build(slots: &[SlotView], leds: &[LedView], brightness: u8) -> Result<[u8; COLOUR_MAP_LEN]> {
    let mut map = [0u8; COLOUR_MAP_LEN];
    let view = |name: &str| leds.iter().find(|l| l.button == name);
    let colour = |s: &str| -> Result<[u8; 3]> { Ok(scale(parse_colour(s)?, brightness)) };
    let optional = |s: &Option<String>, fallback: [u8; 3]| -> Result<[u8; 3]> { s.as_deref().map_or(Ok(fallback), |v| colour(v)) };
    let accent = colour("#4C8DFF")?;
    let logo = view("Logo").map_or(Ok(accent), |l| colour(&l.colour))?;
    put(&mut map, LOGO, logo);
    put(&mut map, INTERNAL_LIGHT, logo); // both come from one colour in the reference (daemon/src/profile.rs:2913-2914)
    for (start, name) in ENCODER_STARTS.into_iter().zip(ENCODER_LIGHTS) {
        // reference order (usb/src/colouring.rs:179-226): colour 0 "inactive" at +1, colour 1 "active" at +0, knob at +2
        let (active, inactive, knob) = match view(name) {
            Some(l) => (colour(&l.colour)?, optional(&l.colour2, accent)?, optional(&l.colour3, accent)?),
            None => (accent, accent, accent),
        };
        put(&mut map, start, active);
        put(&mut map, start + 1, inactive);
        put(&mut map, start + 2, knob);
    }
    for (i, s) in slots.iter().enumerate().take(4) {
        let c = scale(parse_colour(s.color.as_deref().unwrap_or("#2EBD59"))?, brightness);
        let c = view(&format!("Scribble{}", i + 1)).map_or(Ok(c), |l| colour(&l.colour))?;
        put(&mut map, SCRIBBLE_STARTS[i], c);
        // like the reference, only the first two entries of a fader's block are written; the other
        // twelve stay at zero. Observed on the device (fw 1.4.3): entry +0 is the TOP of the bar,
        // +1 the bottom. `colour_one` means bottom everywhere in the bridge, so it goes to +1.
        put(&mut map, FADE_METER_STARTS[i], scale(parse_colour(&s.led.colour_two)?, brightness));
        put(&mut map, FADE_METER_STARTS[i] + 1, scale(parse_colour(&s.led.colour_one)?, brightness));
    }
    for (name, start) in BUTTON_STARTS.iter() {
        let Some(led) = leds.iter().find(|l| l.button == *name) else { continue };
        let c = scale(parse_colour(&led.colour)?, brightness);
        put(&mut map, *start, c);
        put(&mut map, start + 1, optional(&led.colour2, [0, 0, 0])?);
    }
    Ok(map)
}

/// State array in button-bit order (index = bit), from per-name states.
/// Everything off: all colours black (buttons, faders, scribble backlights, logo).
pub fn dark_map() -> [u8; COLOUR_MAP_LEN] {
    [0u8; COLOUR_MAP_LEN]
}

/// All buttons in their dimmed state (with a black colour map: off).
pub fn dark_states() -> [u8; 24] {
    [STATE_DIMMED1; 24]
}

/// An empty scribble display.
pub fn dark_scribble() -> [u8; SCRIBBLE_LEN] {
    render_scribble("", "", "", false)
}

pub fn states_in_bit_order(leds: &[LedView]) -> [u8; 24] {
    let mut out = [STATE_DIMMED1; 24];
    for (bit, name) in crate::protocol::BUTTON_NAMES.iter().enumerate() {
        if let Some(l) = leds.iter().find(|l| l.button == *name) {
            out[bit] = match (l.blink, l.on) {
                (true, _) => STATE_FLASHING,
                (false, true) => STATE_COLOUR1,
                (false, false) => STATE_DIMMED1,
            };
        }
    }
    out
}

// ---------------------------------------------------------------- hardware probe

/// 14 clearly different colours, one per colour slot of a fader (entry k of the block).
const PROBE_COLOURS: [[u8; 3]; 14] = [
    [255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0], [0, 255, 255], [255, 0, 255], [255, 255, 255],
    [255, 128, 0], [128, 0, 255], [255, 105, 180], [0, 128, 128], [160, 82, 45], [173, 255, 47], [128, 128, 128],
];

/// `base` with all 14 colour slots of `fader`'s block written with distinct colours: shows whether
/// the slots beyond the first two do anything on the device (they are never written otherwise).
pub fn probe_map(base: &[u8], fader: usize) -> Vec<u8> {
    let mut map = base.to_vec();
    map.resize(COLOUR_MAP_LEN, 0);
    for (k, c) in PROBE_COLOURS.iter().enumerate() {
        put(&mut map, FADE_METER_STARTS[fader.min(3)] + k, *c);
    }
    map
}

// ---------------------------------------------------------------- scribble rendering

/// Renders up to three text lines into the device bitmap. `invert` fills the strip and
/// draws dark text (used to flag a muted slot).
pub fn render_scribble(top: &str, main: &str, bottom: &str, invert: bool) -> [u8; SCRIBBLE_LEN] {
    let px = gdi::render(top, main, bottom);
    let mut out = [0u8; SCRIBBLE_LEN];
    // The utility never processes the last column/row; keep that edge unlit as well.
    for y in 0..63usize {
        for x in 0..127usize {
            let lit = px[y * 128 + x] != invert;
            if lit {
                out[128 * (y / 8) + x] |= 1 << (y % 8);
            }
        }
    }
    out
}

mod gdi {
    use windows_sys::Win32::Foundation::SIZE;
    use windows_sys::Win32::Graphics::Gdi::*;

    const W: i32 = 128;
    const H: i32 = 64;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    unsafe fn font(height: i32) -> HFONT {
        let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
        CreateFontW(-height, 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, NONANTIALIASED_QUALITY as u32, DEFAULT_PITCH as u32, face.as_ptr())
    }

    unsafe fn extent(dc: HDC, text: &[u16]) -> SIZE {
        let mut s = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut s);
        s
    }

    /// Draws `text` centred at `y_center` with the largest font in `min..=max` that fits `max_width`.
    unsafe fn draw_fit(dc: HDC, text: &str, y_center: i32, max_h: i32, min_h: i32, max_width: i32) {
        let t = wide(text);
        if t.is_empty() {
            return;
        }
        let mut h = max_h;
        loop {
            let f = font(h);
            let old = SelectObject(dc, f);
            let s = extent(dc, &t);
            if s.cx <= max_width || h <= min_h {
                let x = ((W - s.cx) / 2).max(1);
                let y = y_center - s.cy / 2;
                TextOutW(dc, x, y, t.as_ptr(), t.len() as i32);
                SelectObject(dc, old);
                DeleteObject(f);
                return;
            }
            SelectObject(dc, old);
            DeleteObject(f);
            h -= 1;
        }
    }

    /// 128x64 buffer, `true` = lit (text) pixel.
    pub fn render(top: &str, main: &str, bottom: &str) -> Vec<bool> {
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = W;
            bmi.bmiHeader.biHeight = -H; // top-down
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB as u32;
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if bmp.is_null() || bits.is_null() {
                DeleteDC(dc);
                return vec![false; (W * H) as usize];
            }
            let old_bmp = SelectObject(dc, bmp);
            std::ptr::write_bytes(bits as *mut u8, 0, (W * H * 4) as usize);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x00FF_FFFF);
            let has_top = !top.is_empty();
            let has_bottom = !bottom.is_empty();
            let (main_y, main_h) = match (has_top, has_bottom) {
                (true, true) => (32, 22),
                (true, false) => (38, 26),
                (false, true) => (26, 26),
                (false, false) => (32, 30),
            };
            if has_top {
                draw_fit(dc, top, 9, 13, 8, 124);
            }
            draw_fit(dc, main, main_y, main_h, 10, 124);
            if has_bottom {
                draw_fit(dc, bottom, 55, 16, 8, 124);
            }
            GdiFlush();
            let px = std::slice::from_raw_parts(bits as *const u32, (W * H) as usize);
            let out = px.iter().map(|p| (p & 0xFF) > 127).collect();
            SelectObject(dc, old_bmp);
            DeleteObject(bmp);
            DeleteDC(dc);
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(i: usize, colour: &str) -> SlotView {
        SlotView {
            index: i,
            name: format!("S{i}"),
            color: Some(colour.into()),
            muted: false,
            value_text: None,
            group_name: "G".into(),
            led: crate::faderled::FaderLedView { style: crate::model::FaderStyle::Gradient, colour_one: colour.into(), colour_two: colour.into() },
        }
    }

    #[test]
    fn probe_map_writes_all_fourteen_slots_of_one_fader_only() {
        let base = vec![7u8; COLOUR_MAP_LEN];
        let m = probe_map(&base, 1);
        for k in 0..14 {
            let at = (34 + k) * 4;
            assert_ne!(&m[at..at + 4], &[7, 7, 7, 7], "slot {k} of fader 2 is written");
        }
        assert_eq!(&m[34 * 4..34 * 4 + 4], &[0, 0, 255, 0], "slot 0 is red (blue, green, red, 0)");
        assert_eq!(&m[..34 * 4], &base[..34 * 4], "everything before is untouched");
        assert_eq!(&m[48 * 4..], &base[48 * 4..], "the next fader's block is untouched");
    }

    #[test]
    fn colour_one_is_written_to_the_bottom_entry_of_the_bar() {
        let mut v = view(0, "#123456");
        v.led.colour_one = "#00FF00".into(); // bottom
        v.led.colour_two = "#FF0000".into(); // top
        let m = build(&[v, view(1, "#000000"), view(2, "#000000"), view(3, "#000000")], &[], 100).unwrap();
        let at = |e: usize| &m[e * 4..e * 4 + 4];
        assert_eq!(at(FADE_METER_STARTS[0]), &[0, 0, 255, 0], "entry +0 = top of the bar = red (BGR0)");
        assert_eq!(at(FADE_METER_STARTS[0] + 1), &[0, 255, 0, 0], "entry +1 = bottom = green");
    }

    #[test]
    fn dark_means_black_colours_dimmed_buttons_and_an_empty_scribble() {
        assert!(dark_map().iter().all(|b| *b == 0));
        assert!(dark_states().iter().all(|s| *s == STATE_DIMMED1));
        assert_eq!(dark_scribble().to_vec(), render_scribble("", "", "", false).to_vec());
        assert!(dark_scribble().iter().all(|b| *b == dark_scribble()[0]), "no text drawn");
    }

    #[test]
    fn colour_parsing() {
        assert_eq!(parse_colour("#FF8000").unwrap(), [255, 128, 0]);
        assert!(parse_colour("red").is_err());
    }

    #[test]
    fn map_layout_and_byte_order() {
        let slots: Vec<SlotView> = (0..4).map(|i| view(i, "#102030")).collect();
        let leds = vec![LedView { button: "Fader1Mute".into(), on: true, colour: "#FF0000".into(), ..Default::default() }];
        let map = build(&slots, &leds, 100).unwrap();
        // Fader1Mute starts at entry 12: colour 1 = blue, green, red, 0
        assert_eq!(&map[48..52], &[0x00, 0x00, 0xFF, 0x00]);
        assert_eq!(&map[52..56], &[0, 0, 0, 0], "colour 2 is black");
        // scribble 1 colour at entry 0 = slot colour
        assert_eq!(&map[0..4], &[0x30, 0x20, 0x10, 0x00]);
        assert_eq!(COLOUR_MAP_LEN, 520);
        // highest used byte: MicrophoneMute colour 2 ends at 519
        let map = build(&slots, &[LedView { button: "MicrophoneMute".into(), on: false, colour: "#FFFFFF".into(), ..Default::default() }], 100).unwrap();
        assert_eq!(&map[512..516], &[255, 255, 255, 0]);
    }

    #[test]
    fn brightness_scales() {
        let slots: Vec<SlotView> = (0..4).map(|i| view(i, "#FFFFFF")).collect();
        let map = build(&slots, &[], 50).unwrap();
        assert_eq!(&map[0..3], &[127, 127, 127]);
    }

    #[test]
    fn state_array_is_in_bit_order() {
        let leds = vec![
            LedView { button: "Bleep".into(), on: true, colour: "#000000".into(), ..Default::default() },
            LedView { button: "EffectSelect1".into(), on: true, colour: "#000000".into(), blink: true, ..Default::default() },
        ];
        let s = states_in_bit_order(&leds);
        assert_eq!(s[22], STATE_COLOUR1); // Bleep = bit 22
        assert_eq!(s[0], STATE_FLASHING); // EffectSelect1 = bit 0
        assert_eq!(s[1], STATE_DIMMED1);
    }

    #[test]
    fn scribble_has_ink_and_respects_edges() {
        let img = render_scribble("Gruppe", "Musik", "50%", false);
        assert!(img.iter().any(|b| *b != 0), "text produces lit pixels");
        assert!(img.iter().filter(|b| **b != 0).count() > 40);
        // last column (x = 127) is never lit
        for page in 0..8 {
            assert_eq!(img[page * 128 + 127], 0);
        }
        let inv = render_scribble("", "Musik", "", true);
        let lit: u32 = inv.iter().map(|b| b.count_ones()).sum();
        assert!(lit > 5000, "inverted strip is mostly lit, got {lit}");
    }

    #[test]
    fn extras_and_second_colours_land_where_the_reference_has_them() {
        let lv = |button: &str, colour: &str, c2: Option<&str>, c3: Option<&str>| LedView {
            button: button.into(),
            colour: colour.into(),
            colour2: c2.map(str::to_owned),
            colour3: c3.map(str::to_owned),
            ..Default::default()
        };
        let leds = vec![
            lv("Logo", "#010203", None, None),
            lv("EncoderGender", "#100000", Some("#200000"), Some("#300000")),
            lv("Scribble2", "#000040", None, None),
            lv("Bleep", "#000050", Some("#000060"), None),
        ];
        let map = build(&[], &leds, 100).unwrap();
        let at = |entry: usize| &map[entry * 4..entry * 4 + 4];
        // byte order blue, green, red, 0
        assert_eq!(at(10), &[3, 2, 1, 0], "logo");
        assert_eq!(at(8), &[3, 2, 1, 0], "internal light follows the logo");
        assert_eq!(at(92), &[0, 0, 0x10, 0], "gender: active at +0");
        assert_eq!(at(93), &[0, 0, 0x20, 0], "gender: inactive at +1");
        assert_eq!(at(94), &[0, 0, 0x30, 0], "gender: knob at +2");
        assert_eq!(at(89), &[0xFF, 0x8D, 0x4C, 0], "pitch has no override: accent");
        assert_eq!(at(126), &[0x50, 0, 0, 0], "bleep: colour 1");
        assert_eq!(at(127), &[0x60, 0, 0, 0], "bleep: colour 2");
        let map = build(&(0..4).map(|i| view(i, "#00FF00")).collect::<Vec<_>>(), &leds, 100).unwrap();
        assert_eq!(&map[2 * 4..2 * 4 + 4], &[0x40, 0, 0, 0], "scribble 2 overridden");
        assert_eq!(&map[4 * 4..4 * 4 + 4], &[0, 0xFF, 0, 0], "scribble 3 keeps the slot colour");
    }
}
