// ENGMODEL-OWNER-UNIT: FU-FW-UI
//! A module's user interface: the `UIJS` tree and the `PARM` table of a sound module file
//! (open-helixlt-sounds `docs/sound-modules.md` §2 and §4), value scales and value text.
use crate::theme;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use soundpack::json::Json;
use soundpack::module::MAX_METERS;

/// Parameters of a module, at most.
pub const MAX_PARAMS: usize = 40;
/// Knobs under the screen: controls of a page.
pub const KNOBS: usize = 6;
const MAX_CHOICES: usize = 128;
/// Controls and meters on all pages, at most: twice as many as a module can have.
const MAX_ITEMS: usize = 2 * (MAX_PARAMS + MAX_METERS);

/// Bits of [`Param::flags`].
pub const F_SMOOTH: u32 = 1;
pub const F_INT: u32 = 2;
/// Written by the engine (the transport's tempo): never shown, stored or sent.
pub const F_TEMPO: u32 = 4;
/// The parameter is a choice of library item: an impulse response, a neural model.
pub const F_IR: u32 = 8;
pub const F_MODEL: u32 = 16;
/// A switch: while it is on the sound holds its level, such as a freeze.
pub const F_HOLD: u32 = 32;

/// One `PARM` entry.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Param {
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub step: f32,
    pub flags: u32,
}

pub use soundpack::module::PARAM_LEN;

impl Param {
    /// The entries of a `PARM` chunk; `None` if one is not usable. The tools and the studio refuse the same ones.
    // TRLC-LINKS: REQ-FW-258, REQ-FW-261
    pub fn table(b: &[u8]) -> Option<Vec<Param>> {
        if b.len() > MAX_PARAMS * PARAM_LEN {
            return None;
        }
        let entry = |p: soundpack::module::Param| Param {
            min: p.min,
            max: p.max,
            default: p.default,
            step: p.step,
            flags: p.flags,
        };
        let all = soundpack::module::Param::table(b).ok()?;
        Some(all.into_iter().map(entry).collect())
    }
    // TRLC-LINKS: REQ-FW-061
    pub fn is_int(&self) -> bool {
        self.flags & F_INT != 0
    }
    // TRLC-LINKS: REQ-FW-061
    pub fn is_tempo(&self) -> bool {
        self.flags & F_TEMPO != 0
    }
    // TRLC-LINKS: REQ-FW-499
    pub fn is_hold(&self) -> bool {
        self.flags & F_HOLD != 0
    }
    /// The kind of library item the parameter chooses (1 model, 2 impulse response).
    // TRLC-LINKS: REQ-FW-061, REQ-FW-261
    pub fn data_kind(&self) -> Option<u8> {
        match self.flags & (F_IR | F_MODEL) {
            0 => None,
            f if f & F_IR != 0 => Some(2),
            _ => Some(1),
        }
    }
    /// `v` inside the range, on the parameter's step grid; the default for a NaN.
    // TRLC-LINKS: REQ-FW-061
    pub fn clamp(&self, v: f32) -> f32 {
        if v.is_nan() {
            return self.default;
        }
        let v = v.clamp(self.min, self.max);
        let step = if self.is_int() {
            self.step.max(1.0)
        } else {
            self.step
        };
        if step <= 0.0 {
            return v;
        }
        let n = round((v - self.min) / step);
        // on a decimal grid, through the reciprocal: 0.1 steps give 0.3, not 0.30000001
        let r = 1.0 / step;
        let g = if r > 1.5 && (r - round(r)).abs() < 1e-3 * r {
            round((self.min * round(r)) + n) / round(r)
        } else {
            self.min + n * step
        };
        g.clamp(self.min, self.max)
    }
}

// TRLC-LINKS: REQ-FW-258
pub fn round(v: f32) -> f32 {
    if v.abs() > 8.0e6 {
        v
    } else if v < 0.0 {
        (v - 0.5) as i32 as f32
    } else {
        (v + 0.5) as i32 as f32
    }
}

/// Base-2 logarithm of a positive number (error below 2e-6).
// TRLC-LINKS: REQ-FW-061
pub fn log2(x: f32) -> f32 {
    let b = x.max(f32::MIN_POSITIVE).to_bits();
    let mut e = (b >> 23) as i32 - 127;
    let mut m = f32::from_bits((b & 0x7F_FFFF) | 0x3F80_0000);
    if m > core::f32::consts::SQRT_2 {
        m /= 2.0;
        e += 1;
    }
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    let s = t * (2.0 + t2 * (2.0 / 3.0 + t2 * (2.0 / 5.0 + t2 * (2.0 / 7.0 + t2 * 2.0 / 9.0))));
    e as f32 + s * core::f32::consts::LOG2_E
}

/// 2 to the power `x`, for -126..127 (relative error below 1e-6).
// TRLC-LINKS: REQ-FW-061
pub fn exp2(x: f32) -> f32 {
    let x = x.clamp(-126.0, 127.0);
    let n = round(x);
    let f = (x - n) * core::f32::consts::LN_2;
    let p = 1.0
        + f * (1.0
            + f * (0.5 + f * (1.0 / 6.0 + f * (1.0 / 24.0 + f * (1.0 / 120.0 + f / 720.0)))));
    p * f32::from_bits(((n as i32 + 127) as u32) << 23)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Widget {
    Knob,
    Slider,
    Menu,
    Radio,
    Switch,
    Button,
    Number,
    /// A library item (an impulse response or a model) chosen from a list.
    Data,
    /// Shows a level; no control, so it is on no page ([`ModuleUi::meters`]).
    Meter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Lin,
    Log,
    Exp,
}

/// One control of a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Parameter index; for a meter, the meter's number (0..3).
    pub p: u8,
    pub label: String,
    pub widget: Widget,
    pub unit: String,
    pub scale: Scale,
    pub choices: Vec<(String, f32)>,
    pub tip: String,
    /// The parameter's range (a meter's: from its item, or -60..0 dB).
    pub param: Param,
}

/// At most six controls and their title.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub title: String,
    pub items: Vec<Item>,
}

/// A module's user interface.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ModuleUi {
    pub name: String,
    /// Class id (contract §3), 0 when the file does not say.
    pub class: u32,
    /// Pages of controls; one control for each knob.
    pub pages: Vec<Page>,
    /// The meters of all pages, by number. They take no place of a control.
    pub meters: Vec<Item>,
    /// 0xRRGGBB of `look`, if it has one.
    pub color: Option<u32>,
    pub icon: Option<String>,
}

/// Why a `UIJS` chunk cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiError {
    /// Not JSON, or not a UI tree of version 1.
    Syntax,
    /// A control names a parameter the module does not have.
    Param,
    /// Too many parameters, choices or a string that is too long.
    Limit,
}

const DEFAULT_METER: Param = Param {
    min: -60.0,
    max: 0.0,
    default: -60.0,
    step: 0.0,
    flags: 0,
};

/// A string member, cut to `max` characters.
// TRLC-LINKS: REQ-FW-258
fn text(v: &Json, k: &str, max: usize) -> String {
    let s = v.get(k).and_then(Json::str).unwrap_or("");
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

// TRLC-LINKS: REQ-FW-258
fn widget(name: &str, choices: bool) -> Widget {
    const NAMES: [(&str, Widget); 7] = [
        ("slider", Widget::Slider),
        ("menu", Widget::Menu),
        ("radio", Widget::Radio),
        ("switch", Widget::Switch),
        ("button", Widget::Button),
        ("meter", Widget::Meter),
        ("number", Widget::Number),
    ];
    let w = NAMES.iter().find(|n| n.0 == name).map(|n| n.1);
    // a list without entries can only be shown as its number
    let bare = matches!(w, Some(Widget::Menu | Widget::Radio)) && !choices;
    w.filter(|_| !bare).unwrap_or(Widget::Knob)
}

// TRLC-LINKS: REQ-FW-258
fn choices(v: &Json) -> Result<Vec<(String, f32)>, UiError> {
    let a = v.get("choices").map_or(&[][..], Json::items);
    if a.len() > MAX_CHOICES {
        return Err(UiError::Limit);
    }
    a.iter()
        .map(|c| {
            let c = c.items();
            let l = c.first().and_then(Json::str).ok_or(UiError::Syntax)?;
            let v = c.get(1).and_then(Json::num).ok_or(UiError::Syntax)?;
            Ok((l.chars().take(24).collect(), v as f32))
        })
        .collect()
}

/// The number of the control's parameter or meter.
// TRLC-LINKS: REQ-FW-258
fn index(v: &Json) -> Result<usize, UiError> {
    let p = v.get("p").and_then(Json::num).ok_or(UiError::Syntax)?;
    let whole = (0.0..MAX_PARAMS as f64).contains(&p) && p == (p as u32) as f64;
    if whole {
        Ok(p as usize)
    } else {
        Err(UiError::Param)
    }
}

impl Item {
    // TRLC-LINKS: REQ-FW-258
    fn parse(v: &Json, params: &[Param]) -> Result<Item, UiError> {
        let p = index(v)?;
        let choices = choices(v)?;
        let name = v.get("widget").and_then(Json::str).unwrap_or("");
        let widget = widget(name, !choices.is_empty());
        let param = if widget == Widget::Meter {
            Item::meter_range(v)
        } else {
            *params.get(p).ok_or(UiError::Param)?
        };
        let widget = match param.data_kind() {
            Some(_) => Widget::Data,
            None => widget,
        };
        if widget == Widget::Meter && p >= MAX_METERS {
            return Err(UiError::Param);
        }
        let scale = match v.get("scale").and_then(Json::str) {
            // a logarithmic scale needs a positive range
            Some("log") if param.min > 0.0 => Scale::Log,
            Some("exp") => Scale::Exp,
            _ => Scale::Lin,
        };
        Ok(Item {
            p: p as u8,
            label: text(v, "label", 24),
            widget,
            unit: text(v, "unit", 8),
            scale,
            choices,
            tip: text(v, "tip", 160),
            param,
        })
    }

    // TRLC-LINKS: REQ-FW-258
    fn meter_range(v: &Json) -> Param {
        let num = |k: &str| v.get(k).and_then(Json::num).map(|n| n as f32);
        match (num("min"), num("max")) {
            (Some(min), Some(max)) if min < max => Param {
                min,
                max,
                default: min,
                ..DEFAULT_METER
            },
            _ => DEFAULT_METER,
        }
    }

    /// Position 0..1 of a value on the control's scale.
    // TRLC-LINKS: REQ-FW-061, REQ-FW-258
    pub fn norm(&self, v: f32) -> f32 {
        let Param { min, max, .. } = self.param;
        if max <= min {
            return 0.0;
        }
        let v = v.clamp(min, max);
        let u = match self.scale {
            Scale::Lin => (v - min) / (max - min),
            Scale::Log => log2(v / min) / log2(max / min),
            Scale::Exp => {
                let k = (max - min).min(8.0);
                let e = |x: f32| exp2(x * core::f32::consts::LOG2_E);
                (e((v - min) / (max - min) * k) - 1.0) / (e(k) - 1.0)
            }
        };
        u.clamp(0.0, 1.0)
    }

    /// The value at position `u` 0..1 ([`Item::norm`] backwards), on the parameter's grid.
    // TRLC-LINKS: REQ-FW-061, REQ-FW-065
    pub fn at(&self, u: f32) -> f32 {
        let Param { min, max, .. } = self.param;
        let u = u.clamp(0.0, 1.0);
        let v = match self.scale {
            Scale::Lin => min + u * (max - min),
            Scale::Log => min * exp2(u * log2(max / min)),
            Scale::Exp => {
                let k = (max - min).min(8.0);
                let e = exp2(k * core::f32::consts::LOG2_E) - 1.0;
                let ln = log2(1.0 + u * e) / core::f32::consts::LOG2_E;
                min + ln / k * (max - min)
            }
        };
        self.param.clamp(v)
    }

    /// The choice nearest to `v`.
    // TRLC-LINKS: REQ-FW-061, REQ-FW-258
    pub fn choice(&self, v: f32) -> usize {
        let mut best = (0, f32::INFINITY);
        for (i, (_, c)) in self.choices.iter().enumerate() {
            let d = (c - v).abs();
            if d < best.1 {
                best = (i, d);
            }
        }
        best.0
    }

    /// The value after turning the knob by `d` detents from `v`.
    // TRLC-LINKS: REQ-FW-061
    pub fn turn(&self, v: f32, d: i32) -> f32 {
        let p = &self.param;
        if !self.choices.is_empty() {
            let last = self.choices.len() as i32 - 1;
            let i = (self.choice(v) as i32 + d).clamp(0, last);
            return p.clamp(self.choices[i as usize].1);
        }
        match self.widget {
            Widget::Switch => return if d > 0 { p.max } else { p.min },
            Widget::Meter | Widget::Data | Widget::Button => return v,
            _ => {}
        }
        if p.is_int() {
            return p.clamp(v + d as f32 * p.step.max(1.0));
        }
        let to = self.at(self.norm(v) + d as f32 / 100.0);
        // a coarse grid can round a detent back to where it started
        if to == p.clamp(v) {
            p.clamp(v + d as f32 * p.step)
        } else {
            to
        }
    }

    /// Whether a switch or button value means on.
    // TRLC-LINKS: REQ-FW-258
    pub fn is_on(&self, v: f32) -> bool {
        v > (self.param.min + self.param.max) / 2.0
    }

    /// The value as text and its unit ("1.25", "kHz").
    // TRLC-LINKS: REQ-FW-258
    pub fn value_text(&self, v: f32) -> (String, String) {
        if !self.choices.is_empty() {
            return (self.choices[self.choice(v)].0.clone(), String::new());
        }
        if matches!(self.widget, Widget::Switch) {
            let s = if self.is_on(v) { "On" } else { "Off" };
            return (s.into(), String::new());
        }
        let (v, unit, grid) = self.scaled(v);
        let digits = decimals(v, grid);
        let mut s = format!("{v:.digits$}");
        // "-0.0" reads as an error; a real minus is as wide as the figures
        if s.bytes().all(|b| matches!(b, b'-' | b'0' | b'.')) {
            s.retain(|c| c != '-');
        }
        (s.replace('-', "−"), unit)
    }

    /// `v` in the unit it is best read in, that unit and the parameter's step in it.
    // TRLC-LINKS: REQ-FW-258
    fn scaled(&self, v: f32) -> (f32, String, f32) {
        let step = if self.param.is_int() {
            self.param.step.max(1.0)
        } else {
            self.param.step
        };
        let u = self.unit.as_str();
        let (big, name) = match u {
            "Hz" | "hz" => (1000.0, "kHz"),
            "ms" => (1000.0, "s"),
            _ => (f32::INFINITY, ""),
        };
        if v.abs() >= big {
            return (v / big, name.into(), step / big);
        }
        (v, u.into(), step)
    }
}

/// Decimals to show: what the step needs, at most three figures in all (two decimals), four
/// when the step is a half as of a tempo.
// TRLC-LINKS: REQ-FW-258
fn decimals(v: f32, step: f32) -> usize {
    let by_step = if step >= 1.0 {
        0
    } else if step >= 0.0999 {
        1
    } else {
        2
    };
    let a = v.abs();
    let by_size = if a >= 99.95 {
        (step >= 0.25) as usize
    } else if a >= 9.995 {
        1
    } else {
        2
    };
    by_step.min(by_size)
}

impl ModuleUi {
    /// Read a `UIJS` chunk for a module with these parameters. The tempo parameter's control is
    /// left out, and a page of more than six controls becomes several.
    // TRLC-LINKS: REQ-FW-258, REQ-FW-261, REQ-FW-411
    pub fn parse(uijs: &[u8], params: &[Param]) -> Result<ModuleUi, UiError> {
        if params.len() > MAX_PARAMS {
            return Err(UiError::Limit);
        }
        let v = core::str::from_utf8(uijs)
            .ok()
            .and_then(|t| Json::parse(t).ok())
            .ok_or(UiError::Syntax)?;
        if v.get("v").and_then(Json::num) != Some(1.0) {
            return Err(UiError::Syntax);
        }
        let (mut pages, mut meters) = (Vec::new(), Vec::new());
        let Some(Json::Arr(list)) = v.get("pages") else {
            return Err(UiError::Syntax);
        };
        let items = |pg: &Json| pg.get("items").map_or(0, |i| i.items().len());
        if list.iter().map(items).sum::<usize>() > MAX_ITEMS {
            return Err(UiError::Limit);
        }
        for pg in list {
            let (title, mut items) = ModuleUi::page(pg, params)?;
            meters.extend(items.extract_if(.., |i| i.widget == Widget::Meter));
            split(&title, &items, &mut pages);
        }
        meters.sort_by_key(|m| m.p);
        meters.dedup_by_key(|m| m.p);
        let look = v.get("look");
        let class = match v.get("class") {
            Some(Json::Num(n)) => *n as u32,
            Some(Json::Str(s)) => theme::class_id(s),
            _ => 0,
        };
        Ok(ModuleUi {
            name: text(&v, "name", 40),
            class,
            pages,
            meters,
            color: look
                .and_then(|l| l.get("color"))
                .and_then(Json::str)
                .and_then(rgb),
            icon: look
                .map(|l| text(l, "icon", 16))
                .filter(|n| ohfw_gfx::icon(n).is_some()),
        })
    }

    /// Title, controls and meters of a page of the tree.
    // TRLC-LINKS: REQ-FW-258
    fn page(pg: &Json, params: &[Param]) -> Result<(String, Vec<Item>), UiError> {
        let title = text(pg, "title", 24);
        let Some(Json::Arr(list)) = pg.get("items") else {
            return Err(UiError::Syntax);
        };
        let items: Result<Vec<Item>, UiError> =
            list.iter().map(|i| Item::parse(i, params)).collect();
        let mut items = items?;
        items.retain(|i| !i.param.is_tempo());
        Ok((title, items))
    }

    /// The control of parameter `p` (not a meter).
    // TRLC-LINKS: REQ-FW-061, REQ-FW-065
    pub fn item(&self, p: usize) -> Option<&Item> {
        let mut all = self.pages.iter().flat_map(|g| &g.items);
        all.find(|i| i.p as usize == p)
    }
}

/// The screen pages of the controls of one page: six each, in their order.
// TRLC-LINKS: REQ-FW-258
fn split(title: &str, items: &[Item], out: &mut Vec<Page>) {
    for (n, c) in items.chunks(KNOBS).enumerate() {
        let title = match n {
            0 => title.into(),
            _ => format!("{title} {}", n + 1),
        };
        out.push(Page {
            title,
            items: c.to_vec(),
        });
    }
}

/// `#rrggbb`.
// TRLC-LINKS: REQ-FW-258
fn rgb(s: &str) -> Option<u32> {
    let h = s.strip_prefix('#').filter(|h| h.len() == 6)?;
    u32::from_str_radix(h, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    // TRLC-LINKS: REQ-FW-061
    fn item(scale: Scale, (min, max, default, step): (f32, f32, f32, f32), unit: &str) -> Item {
        Item {
            p: 0,
            label: "x".into(),
            widget: Widget::Knob,
            unit: unit.into(),
            scale,
            choices: vec![],
            tip: String::new(),
            param: Param {
                min,
                max,
                default,
                step,
                flags: 0,
            },
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-061
    fn logarithm_and_power() {
        for x in [1e-6f32, 0.1, 0.7, 1.0, 1.5, 20.0, 440.0, 20000.0] {
            assert!((log2(x) - x.log2()).abs() < 1e-5, "{x}");
            assert!((exp2(log2(x)) / x - 1.0).abs() < 1e-5, "{x}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-061, REQ-FW-258
    fn scales_go_both_ways() {
        for s in [Scale::Lin, Scale::Log, Scale::Exp] {
            let i = item(s, (20.0, 20000.0, 1000.0, 0.0), "Hz");
            for k in 0..=10 {
                let u = k as f32 / 10.0;
                assert!((i.norm(i.at(u)) - u).abs() < 2e-3, "{s:?} {u}");
            }
        }
        assert!((item(Scale::Log, (20.0, 20000.0, 1000.0, 0.0), "").at(0.5) - 632.4).abs() < 1.0);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-061, REQ-FW-258
    fn an_exponential_scale_reaches_its_end_also_when_it_is_short() {
        let i = item(Scale::Exp, (0.0, 1.0, 0.0, 0.0), "");
        assert!((i.norm(0.5) - 0.3775).abs() < 1e-3, "{}", i.norm(0.5));
        assert!((i.norm(1.0) - 1.0).abs() < 1e-4);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-061
    fn turning_always_moves() {
        let i = item(Scale::Log, (20.0, 20000.0, 1000.0, 10.0), "Hz");
        let mut v = 20.0;
        for _ in 0..2000 {
            let n = i.turn(v, 1);
            assert!(n > v || v == 20000.0, "{v}");
            v = n;
        }
        assert_eq!(v, 20000.0);
        let i = item(Scale::Lin, (0.0, 1.0, 0.5, 0.1), "");
        assert_eq!(i.turn(0.2, 1), 0.3);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-061
    fn a_hundred_detents_cover_the_scale() {
        for s in [Scale::Lin, Scale::Log, Scale::Exp] {
            let i = item(s, (20.0, 20000.0, 1000.0, 0.0), "Hz");
            let turned = |from: f32, d: i32| i.norm(i.turn(from, d));
            assert!((turned(20.0, 1) - 0.01).abs() < 2e-3, "{s:?}");
            assert!((turned(20.0, 25) - 0.25).abs() < 2e-3, "{s:?}");
            assert!((turned(20000.0, -25) - 0.75).abs() < 2e-3, "{s:?}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258, REQ-FW-061
    fn a_switch_is_on_above_the_middle_and_turns_to_its_ends() {
        let mut i = item(Scale::Lin, (0.0, 1.0, 0.0, 1.0), "");
        i.widget = Widget::Switch;
        assert_eq!(
            [0.0, 0.4, 0.6, 1.0].map(|v| i.is_on(v)),
            [false, false, true, true]
        );
        assert_eq!(
            (i.value_text(0.0).0, i.value_text(1.0).0),
            ("Off".into(), "On".into())
        );
        assert_eq!((i.turn(0.0, 3), i.turn(1.0, -1)), (1.0, 0.0));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn value_text() {
        let t = |i: &Item, v| {
            let (a, b) = i.value_text(v);
            format!("{a} {b}")
        };
        let hz = item(Scale::Log, (20.0, 20000.0, 1000.0, 1.0), "Hz");
        assert_eq!(
            (t(&hz, 440.0), t(&hz, 1250.0)),
            ("440 Hz".into(), "1.25 kHz".into())
        );
        let db = item(Scale::Lin, (-60.0, 12.0, 0.0, 0.1), "dB");
        assert_eq!(
            (t(&db, -0.01), t(&db, -12.5)),
            ("0.0 dB".into(), "−12.5 dB".into())
        );
        let pc = item(Scale::Lin, (0.0, 100.0, 50.0, 1.0), "%");
        assert_eq!(t(&pc, 50.0), "50 %");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn a_value_has_three_figures_and_what_its_step_needs() {
        for (step, v, want) in [
            (0.01, 9.99, 2),
            (0.01, 9.996, 1),
            (0.01, 99.9, 1),
            (0.01, 99.96, 0),
            (0.1, 5.0, 1),
            (0.1, 120.0, 0),
            (0.25, 120.0, 1),
            (0.5, 120.0, 1),
            (1.0, 5.0, 0),
        ] {
            assert_eq!(decimals(v, step), want, "{v} in steps of {step}");
        }
    }

    /// A page of nine controls, the last one the tempo, with nine parameters.
    // TRLC-LINKS: REQ-FW-258, REQ-FW-261
    fn nine() -> (String, Vec<Param>) {
        let p = Param {
            min: 0.0,
            max: 1.0,
            default: 0.5,
            step: 0.01,
            flags: 0,
        };
        let mut ps = vec![p; 9];
        ps[8].flags = F_TEMPO;
        let one = |i| format!(r#"{{"p":{i},"label":"C{i}","widget":"holo"}}"#);
        let items: Vec<String> = (0..9).map(one).collect();
        let items = items.join(",");
        let tree = format!(
            r##"{{"v":1,"name":"N","class":"delay","pages":[{{"title":"Main","items":[{items}]}}],"look":{{"color":"#102030","icon":"bogus"}}}}"##
        );
        (tree, ps)
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258, REQ-FW-261
    fn a_long_page_becomes_two() {
        let (tree, ps) = nine();
        let u = ModuleUi::parse(tree.as_bytes(), &ps).unwrap();
        assert_eq!((u.class, u.pages.len(), u.color), (7, 2, Some(0x102030)));
        let second = &u.pages[1];
        assert_eq!((second.title.as_str(), second.items.len()), ("Main 2", 2));
        assert!(u.item(8).is_none(), "the tempo parameter is not shown");
        let first = &u.pages[0].items[0];
        assert_eq!((first.widget, u.icon), (Widget::Knob, None));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn meters_take_no_knob() {
        let (_, ps) = nine();
        let meter = |p: u32| format!(r#"{{"p":{p},"label":"M{p}","widget":"meter"}}"#);
        let one = |i: u32| format!(r#"{{"p":{i},"label":"C{i}","widget":"knob"}}"#);
        let mut items: Vec<String> = (0..6).map(one).collect();
        items.insert(0, meter(1));
        items.insert(3, meter(0));
        let (a, b) = (items.join(","), meter(2));
        let tree = format!(
            r#"{{"v":1,"pages":[{{"title":"A","items":[{a}]}},{{"title":"B","items":[{b}]}}]}}"#
        );
        let u = ModuleUi::parse(tree.as_bytes(), &ps).unwrap();
        assert_eq!(u.pages.len(), 1, "a page of meters only is no page");
        let first: Vec<u8> = u.pages[0].items.iter().map(|i| i.p).collect();
        assert_eq!(first, [0, 1, 2, 3, 4, 5]);
        let meters: Vec<u8> = u.meters.iter().map(|m| m.p).collect();
        assert_eq!(meters, [0, 1, 2]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258, REQ-FW-261
    fn damaged_trees_are_refused() {
        let (tree, ps) = nine();
        let parse = |b: &[u8], n: usize| ModuleUi::parse(b, &ps[..n]).err();
        assert_eq!(parse(tree.as_bytes(), 3), Some(UiError::Param));
        assert_eq!(parse(b"{}", 9), Some(UiError::Syntax));
        let cuts = 0..tree.len();
        assert!(cuts
            .into_iter()
            .all(|n| parse(&tree.as_bytes()[..n], 9).is_some()));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-261
    fn parameter_tables() {
        let mut b = Vec::new();
        for f in [0.0f32, 1.0, 0.5, 0.1] {
            b.extend_from_slice(&f.to_le_bytes());
        }
        b.extend_from_slice(&3u32.to_le_bytes());
        assert_eq!(Param::table(&b).unwrap()[0].flags, 3);
        assert!(Param::table(&b[..19]).is_none());
        b[8..12].copy_from_slice(&9.0f32.to_le_bytes());
        assert!(Param::table(&b).is_none(), "default outside the range");
        b[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Param::table(&b).is_none());
        b[..4].copy_from_slice(&(-3e38f32).to_le_bytes());
        b[4..8].copy_from_slice(&3e38f32.to_le_bytes());
        b[8..12].fill(0);
        assert!(Param::table(&b).is_none(), "no finite span");
    }
}
