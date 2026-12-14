//! Launch options, so another app (UtilityDeck) can open HybridGauge in place of its own window.
//!
//! ```text
//! hybrid-gauge.exe [--view=compact|full] [--window-rect=X,Y,W,H]
//! ```
//!
//! - `--view`: which screen to show. Omitted: `full`, the screen HybridGauge has always had.
//! - `--window-rect`: the outer window rectangle, in physical screen pixels, as Win32
//!   `GetWindowRect` reports it. Omitted, or overlapping no monitor: the default placement.
//!
//! Only `--name=value` is accepted. Anything else is ignored rather than refused, so a bad
//! option can never keep the app from starting. When an option is given twice, the last valid
//! value wins. None of these options can touch a fan.

use serde::Serialize;

/// Win32 window coordinates are 16-bit at heart; anything beyond is not a real screen position.
const COORD_LIMIT: i32 = 32_767;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    #[default]
    Full,
    Compact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x:      i32,
    pub y:      i32,
    pub width:  u32,
    pub height: u32,
}

impl Rect {
    fn overlaps(&self, other: &Rect) -> bool {
        let (ax, ay, bx, by) = (self.x as i64, self.y as i64, other.x as i64, other.y as i64);
        ax < bx + other.width as i64
            && bx < ax + self.width as i64
            && ay < by + other.height as i64
            && by < ay + self.height as i64
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub view:        View,
    pub window_rect: Option<Rect>,
}

/// Reads the options from the arguments after the program name.
/// Also returns the arguments that were ignored, so they can be logged.
pub fn parse<I, S>(args: I) -> (LaunchOptions, Vec<String>)
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut options = LaunchOptions::default();
    let mut ignored = Vec::new();
    for arg in args {
        let arg = arg.into();
        match arg.split_once('=') {
            Some(("--view", "full")) => options.view = View::Full,
            Some(("--view", "compact")) => options.view = View::Compact,
            Some(("--window-rect", value)) => match parse_rect(value) {
                Some(rect) => options.window_rect = Some(rect),
                None => ignored.push(arg),
            },
            _ => ignored.push(arg),
        }
    }
    (options, ignored)
}

pub fn from_env() -> LaunchOptions {
    let args = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned());
    let (options, ignored) = parse(args);
    for arg in ignored {
        eprintln!("[HybridGauge] Ignored launch option: {arg}");
    }
    options
}

/// False when the rectangle lies outside every monitor, e.g. one that has been unplugged since.
pub fn is_on_screen(rect: &Rect, monitors: &[Rect]) -> bool {
    monitors.iter().any(|m| rect.overlaps(m))
}

fn parse_rect(value: &str) -> Option<Rect> {
    let parts: Vec<&str> = value.split(',').collect();
    let [x, y, width, height] = parts.as_slice() else { return None };
    let (width, height) = (parse_int(width)?, parse_int(height)?);
    if width < 1 || height < 1 {
        return None;
    }
    Some(Rect { x: parse_int(x)?, y: parse_int(y)?, width: width as u32, height: height as u32 })
}

/// Plain decimal: an optional minus sign and digits. No `+`, spaces or other notations,
/// which `str::parse` would partly accept and which are far more likely a bug than intent.
fn parse_int(text: &str) -> Option<i32> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: i32 = text.parse().ok()?;
    (-COORD_LIMIT..=COORD_LIMIT).contains(&value).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    fn options(args: &[&str]) -> LaunchOptions {
        parse(args.iter().copied()).0
    }

    #[test]
    fn no_options_means_the_full_screen_at_the_default_place() {
        assert_eq!(options(&[]), LaunchOptions { view: View::Full, window_rect: None });
    }

    #[test]
    fn view_and_rect_are_read() {
        assert_eq!(
            options(&["--view=compact", "--window-rect=-1920,-8,480,820"]),
            LaunchOptions { view: View::Compact, window_rect: Some(rect(-1920, -8, 480, 820)) }
        );
        assert_eq!(options(&["--view=full"]).view, View::Full);
    }

    #[test]
    fn options_work_on_their_own() {
        assert_eq!(options(&["--view=compact"]).window_rect, None);
        assert_eq!(options(&["--window-rect=0,0,800,600"]).view, View::Full);
    }

    #[test]
    fn unusable_options_are_ignored_and_reported() {
        let bad = [
            "--view=Compact",
            "--view=mini",
            "--view",
            "--compact",
            "compact",
            "--window-rect",
            "--window-rect=",
            "--window-rect=1,2,3",
            "--window-rect=1,2,3,4,5",
            "--window-rect=1, 2,3,4",
            "--window-rect=+1,2,3,4",
            "--window-rect=1,2,0,4",
            "--window-rect=1,2,3,-4",
            "--window-rect=1.5,2,3,4",
            "--window-rect=40000,0,100,100",
            "--window-rect=0,0,99999999999,100",
            "--window-rect=a,b,c,d",
            "--window-rect=-,0,1,1",
            "--WINDOW-RECT=0,0,1,1",
        ];
        for arg in bad {
            let (parsed, ignored) = parse([arg]);
            assert_eq!(parsed, LaunchOptions::default(), "{arg}");
            assert_eq!(ignored, vec![arg.to_string()], "{arg}");
        }
    }

    #[test]
    fn the_space_separated_form_is_not_accepted() {
        let (parsed, ignored) = parse(["--view", "compact"]);
        assert_eq!(parsed, LaunchOptions::default());
        assert_eq!(ignored.len(), 2);
    }

    #[test]
    fn the_last_valid_value_wins_and_a_bad_one_changes_nothing() {
        let parsed = options(&[
            "--view=compact",
            "--view=full",
            "--window-rect=0,0,100,100",
            "--window-rect=10,10,200,200",
            "--view=bogus",
            "--window-rect=bogus",
        ]);
        assert_eq!(parsed, LaunchOptions { view: View::Full, window_rect: Some(rect(10, 10, 200, 200)) });
    }

    #[test]
    fn limits_are_inclusive() {
        assert_eq!(
            options(&["--window-rect=-32767,32767,32767,1"]).window_rect,
            Some(rect(-32767, 32767, 32767, 1))
        );
        assert_eq!(options(&["--window-rect=-32768,0,1,1"]).window_rect, None);
    }

    #[test]
    fn a_rect_counts_as_on_screen_if_any_part_overlaps_a_monitor() {
        let monitors = [rect(0, 0, 1920, 1080), rect(-2560, -360, 2560, 1440)];
        assert!(is_on_screen(&rect(100, 100, 480, 820), &monitors));
        assert!(is_on_screen(&rect(-7, -7, 1934, 1094), &monitors), "maximized, with invisible borders");
        assert!(is_on_screen(&rect(1900, 1000, 480, 820), &monitors), "mostly off the edge");
        assert!(is_on_screen(&rect(-1000, 200, 480, 820), &monitors), "second monitor");
    }

    #[test]
    fn a_rect_outside_every_monitor_is_off_screen() {
        let monitors = [rect(0, 0, 1920, 1080)];
        assert!(!is_on_screen(&rect(1920, 0, 480, 820), &monitors), "touching the edge only");
        assert!(!is_on_screen(&rect(-3000, 0, 480, 820), &monitors), "unplugged monitor");
        assert!(!is_on_screen(&rect(0, 0, 480, 820), &[]));
    }

    #[test]
    fn the_view_reaches_the_page_in_lowercase() {
        assert_eq!(serde_json::to_string(&View::Compact).unwrap(), "\"compact\"");
        assert_eq!(serde_json::to_string(&View::Full).unwrap(), "\"full\"");
    }
}
