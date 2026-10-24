//! Fader LED colours: the pure part. Formula as in API.md ("Farbformel relative"): the value is
//! rounded to sixteenths, then interpolated linearly per RGB channel between neighbouring stops.

use crate::model::{ColourStop, FaderLed, FaderStyle, LedMode};

pub const DEFAULT_COLOUR: &str = "#2EBD59";
const STEPS: f32 = 16.0;

/// Rounds a value to sixteenths so that colour rewrites stay rare.
pub fn quantise(v: f32) -> f32 {
    (v.clamp(0.0, 1.0) * STEPS).round() / STEPS
}

pub fn parse(hex: &str) -> Option<[u8; 3]> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

pub fn hex(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// Colour at `v` (0..1) on the stop ruler; None if the stops are unusable.
pub fn colour_at(stops: &[ColourStop], v: f32) -> Option<String> {
    let first = stops.first()?;
    let v = quantise(v);
    if v <= first.pos {
        return parse(&first.color).map(hex);
    }
    for w in stops.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if v <= b.pos {
            let (ca, cb) = (parse(&a.color)?, parse(&b.color)?);
            let t = if b.pos > a.pos { (v - a.pos) / (b.pos - a.pos) } else { 1.0 };
            let mix = |i: usize| (ca[i] as f32 + (cb[i] as f32 - ca[i] as f32) * t).round().clamp(0.0, 255.0) as u8;
            return Some(hex([mix(0), mix(1), mix(2)]));
        }
    }
    stops.last().and_then(|s| parse(&s.color)).map(hex)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FaderLedView {
    pub style: FaderStyle,
    pub colour_one: String,
    pub colour_two: String,
}

/// What is written to the device for one fader. `base` is the slot/group colour, `value` the
/// position or level (0..1) that drives `relative` mode.
pub fn compute(led: &FaderLed, base: &str, value: f32, swap: bool) -> FaderLedView {
    let base = parse(base).map(hex).unwrap_or_else(|| DEFAULT_COLOUR.into());
    let (one, two) = match (led.mode, led.stops.as_slice()) {
        (_, []) => (base.clone(), base),
        (LedMode::Static, stops) => {
            let f = parse(&stops[0].color).map(hex).unwrap_or_else(|| base.clone());
            let l = parse(&stops[stops.len() - 1].color).map(hex).unwrap_or(base);
            (f, l)
        }
        (LedMode::Relative, stops) => {
            let c = colour_at(stops, value).unwrap_or(base);
            (c.clone(), c)
        }
    };
    if swap {
        FaderLedView { style: led.style, colour_one: two, colour_two: one }
    } else {
        FaderLedView { style: led.style, colour_one: one, colour_two: two }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::LedSource;

    fn stops(list: &[(f32, &str)]) -> Vec<ColourStop> {
        list.iter().map(|(p, c)| ColourStop { pos: *p, color: (*c).into() }).collect()
    }

    fn gyr() -> Vec<ColourStop> {
        stops(&[(0.0, "#00FF00"), (0.5, "#FFFF00"), (1.0, "#FF0000")])
    }

    #[test]
    fn quantising_rounds_to_sixteenths() {
        assert_eq!(quantise(0.0), 0.0);
        assert_eq!(quantise(1.0), 1.0);
        assert_eq!(quantise(0.26), 0.25);
        assert_eq!(quantise(0.29), 0.3125);
        assert_eq!(quantise(-3.0), 0.0);
        assert_eq!(quantise(9.0), 1.0);
    }

    #[test]
    fn colours_interpolate_per_channel() {
        let s = gyr();
        assert_eq!(colour_at(&s, 0.0).unwrap(), "#00FF00");
        assert_eq!(colour_at(&s, 0.5).unwrap(), "#FFFF00");
        assert_eq!(colour_at(&s, 1.0).unwrap(), "#FF0000");
        assert_eq!(colour_at(&s, 0.25).unwrap(), "#80FF00", "halfway green -> yellow");
        assert_eq!(colour_at(&s, 0.75).unwrap(), "#FF8000", "halfway yellow -> red");
    }

    #[test]
    fn values_outside_the_stops_take_the_end_colours() {
        let s = stops(&[(0.25, "#0000FF"), (0.75, "#FF0000")]);
        assert_eq!(colour_at(&s, 0.0).unwrap(), "#0000FF");
        assert_eq!(colour_at(&s, 1.0).unwrap(), "#FF0000");
        assert_eq!(colour_at(&[], 0.5), None);
    }

    #[test]
    fn static_uses_the_first_and_last_stop_only() {
        let led = FaderLed { stops: gyr(), ..FaderLed::default() };
        let v = compute(&led, "#123456", 0.9, false);
        assert_eq!((v.colour_one.as_str(), v.colour_two.as_str()), ("#00FF00", "#FF0000"));
        assert_eq!(v, compute(&led, "#123456", 0.1, false), "static does not depend on the value");
    }

    #[test]
    fn relative_follows_the_value_and_writes_one_colour() {
        let led = FaderLed { mode: LedMode::Relative, source: LedSource::Position, stops: gyr(), ..FaderLed::default() };
        let low = compute(&led, "#000000", 0.0, false);
        let mid = compute(&led, "#000000", 0.5, false);
        let high = compute(&led, "#000000", 1.0, false);
        assert_eq!(low.colour_one, "#00FF00");
        assert_eq!(mid.colour_one, "#FFFF00");
        assert_eq!(high.colour_one, "#FF0000");
        assert_eq!(high.colour_one, high.colour_two);
        // two values inside one sixteenth give the same colour: no extra device write
        assert_eq!(compute(&led, "#000000", 0.500, false), compute(&led, "#000000", 0.52, false));
    }

    #[test]
    fn no_stops_means_one_colour_in_the_base_colour() {
        let v = compute(&FaderLed::default(), "#3B82F6", 0.3, false);
        assert_eq!((v.colour_one.as_str(), v.colour_two.as_str()), ("#3B82F6", "#3B82F6"));
        assert_eq!(v.style, FaderStyle::Gradient);
        let bad = compute(&FaderLed::default(), "nonsense", 0.3, false);
        assert_eq!(bad.colour_one, DEFAULT_COLOUR);
    }

    #[test]
    fn swap_exchanges_the_two_colours() {
        let led = FaderLed { stops: stops(&[(0.0, "#000000"), (1.0, "#FFFFFF")]), ..FaderLed::default() };
        let v = compute(&led, "#000000", 0.0, true);
        assert_eq!((v.colour_one.as_str(), v.colour_two.as_str()), ("#FFFFFF", "#000000"));
    }

    #[test]
    fn validation_rules() {
        let mut e = Vec::new();
        FaderLed { stops: stops(&[(0.0, "#00FF00")]), ..FaderLed::default() }.validate("x", &mut e);
        assert_eq!(e.len(), 1, "one stop alone is not enough");
        let mut e = Vec::new();
        FaderLed { stops: stops(&[(0.5, "#00FF00"), (0.5, "#FF0000")]), ..FaderLed::default() }.validate("x", &mut e);
        assert_eq!(e.len(), 1, "positions must ascend strictly");
        let mut e = Vec::new();
        FaderLed { stops: stops(&[(0.0, "green"), (1.0, "#FF0000")]), ..FaderLed::default() }.validate("x", &mut e);
        assert_eq!(e.len(), 1, "colours must be #RRGGBB");
        assert!(FaderLed { stops: gyr(), ..FaderLed::default() }.check().is_empty());
        assert!(FaderLed::default().check().is_empty());
        let nine: Vec<ColourStop> = (0..9).map(|i| ColourStop { pos: i as f32 / 10.0, color: "#FFFFFF".into() }).collect();
        assert!(!FaderLed { stops: nine, ..FaderLed::default() }.check().is_empty());
    }

    #[test]
    fn style_bytes_match_the_firmware_mapping() {
        assert_eq!(FaderStyle::TwoColour.bytes(), (0, 0));
        assert_eq!(FaderStyle::Gradient.bytes(), (1, 0));
        assert_eq!(FaderStyle::Meter.bytes(), (0, 1));
        assert_eq!(FaderStyle::GradientMeter.bytes(), (1, 1));
    }
}
