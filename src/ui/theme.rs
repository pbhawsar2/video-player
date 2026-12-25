use crate::config::clamp_scale;
use gtk4::prelude::*;
use libadwaita::{ColorScheme, StyleManager};

const DARK: &str = ":root {
    --canvas: #101116;
    --sidebar: #15161D;
    --surface: #1B1D25;
    --control: #272A35;
    --hover: #343947;
    --input: #12141B;
    --ink: #F5F7FF;
    --secondary: #D1D6E5;
    --muted: #A5AEC4;
    --quiet: #79849E;
    --focus: #98B4FF;
    --ring: #89A6FF;
    --positive: #53DFB1;
    --warning: #FFD080;
    --danger: #FF8896;
    --selected: #263554;
    --alert: #401F2D;
    --pending: #332B20;
    --connected: #153830;
}";
const LIGHT: &str = ":root {
    --canvas: #F4F6FA;
    --sidebar: #EDF0F6;
    --surface: #FFFFFF;
    --control: #EDF1F8;
    --hover: #DFE6F3;
    --input: #F7F9FD;
    --ink: #171B29;
    --secondary: #35415A;
    --muted: #53617B;
    --quiet: #64718A;
    --focus: #3055BD;
    --ring: #4665DA;
    --positive: #087655;
    --warning: #925000;
    --danger: #BC2644;
    --selected: #E2EAFF;
    --alert: #FFE6EA;
    --pending: #FFF0CF;
    --connected: #D6F7EE;
}";

/// Keep the palette independent of geometry so zoom and appearance can change separately.
pub fn appearance_menu() -> gtk4::MenuButton {
    let path = crate::config::config_dir().join("appearance");
    let manager = StyleManager::default();
    let selected = std::fs::read_to_string(&path).unwrap_or_default();
    let modes = [
        ("System", ColorScheme::Default),
        ("Light", ColorScheme::ForceLight),
        ("Dark", ColorScheme::ForceDark),
    ];
    let index = modes
        .iter()
        .position(|(name, _)| *name == selected.trim())
        .unwrap_or(0);
    manager.set_color_scheme(modes[index].1);
    let palette = gtk4::CssProvider::new();
    palette.load_from_string(if manager.is_dark() { DARK } else { LIGHT });
    gtk4::style_context_add_provider_for_display(
        &gtk4::gdk::Display::default().expect("GTK display"),
        &palette,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    manager.connect_dark_notify(move |style| {
        palette.load_from_string(if style.is_dark() { DARK } else { LIGHT });
    });

    let popover = gtk4::Popover::builder().has_arrow(false).build();
    popover.add_css_class("appearance");
    let list = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let group = gtk4::CheckButton::with_label("System");
    for (i, (name, scheme)) in modes.into_iter().enumerate() {
        let item = if i == 0 {
            group.clone()
        } else {
            let button = gtk4::CheckButton::with_label(name);
            button.set_group(Some(&group));
            button
        };
        item.set_active(i == index);
        let file = path.clone();
        let menu = popover.downgrade();
        item.connect_toggled(move |button| {
            if button.is_active() {
                StyleManager::default().set_color_scheme(scheme);
                if let Err(error) = gtk4::glib::file_set_contents(&file, name.as_bytes()) {
                    eprintln!("Could not save appearance: {error}");
                }
                if let Some(menu) = menu.upgrade() {
                    menu.popdown();
                }
            }
        });
        list.append(&item);
    }
    popover.set_child(Some(&list));
    let menu = gtk4::MenuButton::builder()
        .icon_name("weather-clear-symbolic")
        .tooltip_text("Appearance")
        .popover(&popover)
        .valign(gtk4::Align::Center)
        .build();
    menu.add_css_class("appearance");
    menu
}

pub fn spx(base_px: f64, scale: f64) -> i32 {
    (base_px * clamp_scale(scale)).round().max(1.0) as i32
}

pub fn build_css(scale: f64) -> String {
    let s = clamp_scale(scale);
    let pt = |base: f64| -> String {
        let v = ((base * s) * 2.0).round() / 2.0;
        format!("{v:.1}pt")
    };
    let px = |base: f64| -> i32 { spx(base, s) };

    let f_brand = pt(11.5);
    let f_body = pt(9.2);
    let f_pill = pt(8.6);
    let f_mono_sm = pt(8.1);
    let f_heading = pt(11.0);
    let f_sub = pt(8.5);
    let f_hud = pt(8.4);

    let pad_hdr_v = px(6.0);
    let pad_hdr_h = px(14.0).max(14);
    let pad_card = px(16.0);
    let hdr_btn_h = px(27.0);
    let osd_btn_h = px(30.0);
    let osd_icon_sz = px(20.0);
    let toolbar_icon = px(18.0);
    let track = 2 * px(3.0);
    let thumb = 2 * px(8.0);
    let core = thumb - 4; // Two 2px borders
    let inset = (thumb - track) / 2;
    let pad_btn_h = px(10.0);
    let px_chip_w = px(100.0);

    format!(
        r#"

menubutton.appearance > button {{
    -gtk-icon-size: {toolbar_icon}px;
    min-width: {hdr_btn_h}px;
    min-height: {hdr_btn_h}px;
    padding: 0;
    border: none;
    border-radius: 6px;
    background: var(--control);
    color: var(--secondary);
}}
menubutton.appearance > button:hover {{
    background: var(--hover);
    color: var(--focus);
}}
popover.appearance > contents {{
    padding: {px_4}px;
    background: var(--surface);
    border: 1px solid alpha(var(--muted), 0.24);
    border-radius: 9px;
}}
popover.appearance checkbutton {{
    min-height: {hdr_btn_h}px;
    padding: 0 {pad_btn_h}px;
    border-radius: 6px;
    color: var(--secondary);
    font-size: {f_pill};
    font-weight: 600;
}}
popover.appearance checkbutton:hover {{ background: var(--hover); }}
popover.appearance checkbutton:checked {{ color: var(--focus); }}
button:focus-visible, checkbutton:focus-visible, entry:focus-within {{
    outline: 2px solid var(--focus);
    outline-offset: -2px;
}}
window, .root-canvas {{
    background-color: #000000;
    color: var(--ink);
    font-family: "Adwaita Sans", sans-serif;
    font-size: {f_body};
}}

.welcome-bg {{
    background-color: var(--canvas);
}}

.top-header {{
    background-color: var(--surface);
    border-bottom: 1px solid alpha(var(--muted), 0.11);
    padding: {pad_hdr_v}px {pad_hdr_h}px;
}}

.top-header.playing-hdr {{
    background-color: var(--surface);
    border-bottom: none;
}}

.brand-title {{
    color: var(--ink);
    font-weight: 800;
    font-size: {f_brand};
    letter-spacing: -0.35px;
}}

.now-playing-title {{
    color: var(--secondary);
    font-size: {f_pill};
    font-weight: 600;
}}

.video-canvas {{
    background-color: #000000;
}}

.welcome-card {{
    background-color: var(--surface);
    border: 1.5px solid alpha(var(--muted), 0.16);
    border-radius: 14px;
    padding: {pad_card}px;
}}

.welcome-title {{
    color: var(--ink);
    font-size: {f_heading};
    font-weight: 700;
}}

.welcome-sub {{
    color: var(--muted);
    font-size: {f_sub};
}}

button.vp-btn, menubutton.vp-speed > button {{
    -gtk-icon-size: {toolbar_icon}px;
    background-image: none;
    box-shadow: none;
    margin: 0;
    min-height: {hdr_btn_h}px;
    min-width: 0;
    padding: 0 {pad_btn_h}px;
    border-radius: 6px;
    border: none;
    background-color: var(--control);
    color: var(--secondary);
    font-size: {f_pill};
    font-weight: 600;
    transition: background-color 120ms ease, color 120ms ease;
}}

button.vp-btn:hover, menubutton.vp-speed > button:hover {{
    background-color: var(--hover);
    color: var(--ink);
}}

button.vp-btn.hdr-open {{
    background-color: alpha(var(--focus), 0.15);
    color: var(--focus);
    border: none;
}}

button.vp-btn.hdr-open:hover {{
    background-color: alpha(var(--focus), 0.26);
    color: var(--ink);
}}

button.vp-btn.primary-cta {{
    background-color: #395BD6;
    color: #FFFFFF;
    border: none;
    padding: 0 {pad_btn_h}px;
    min-height: {hdr_btn_h}px;
    border-radius: 6px;
}}

button.vp-btn.primary-cta:hover {{
    background-color: #304EC2;
}}

button.vp-btn.emerald-chip {{
    min-width: {px_chip_w}px;
    background-color: alpha(var(--positive), 0.11);
    color: var(--positive);
    border: none;
    font-family: "Adwaita Mono", monospace;
    font-size: {f_mono_sm};
    padding: 0 {px_8}px;
}}

button.vp-btn.emerald-chip:hover {{
    background-color: alpha(var(--positive), 0.21);
}}

button.vp-btn.amber-chip {{
    min-width: {px_chip_w}px;
    background-color: alpha(var(--warning), 0.11);
    color: var(--warning);
    border: none;
    font-family: "Adwaita Mono", monospace;
    font-size: {f_mono_sm};
    padding: 0 {px_8}px;
}}

button.vp-btn.amber-chip:hover {{
    background-color: alpha(var(--warning), 0.21);
}}

button.osd-icon-btn {{
    background-image: none;
    box-shadow: none;
    margin: 0;
    min-height: {osd_btn_h}px;
    min-width: {osd_btn_h}px;
    padding: 0;
    border: none;
    border-radius: 7px;
    background-color: alpha(var(--ink), 0.07);
    color: var(--ink);
    -gtk-icon-size: {osd_icon_sz}px;
}}

button.osd-icon-btn:hover {{
    background-color: alpha(var(--focus), 0.22);
    color: var(--ink);
}}

menubutton.vp-speed > button {{
    min-height: {osd_btn_h}px;
    background-color: alpha(var(--ink), 0.10);
    color: var(--ink);
    font-family: "Adwaita Mono", monospace;
    font-size: {f_pill};
    font-weight: 700;
    padding: 0 {pad_btn_h}px;
}}

menubutton.vp-speed > button:hover {{
    background-color: alpha(var(--focus), 0.24);
    color: var(--ink);
}}

popover.speed-popover > contents {{
    background-color: var(--surface);
    border: 1px solid alpha(var(--muted), 0.24);
    border-radius: 9px;
    padding: {px_4}px;
    box-shadow: 0 10px 26px rgba(0, 0, 0, 0.20);
}}

button.speed-choice {{
    background-image: none;
    box-shadow: none;
    border: none;
    min-height: {hdr_btn_h}px;
    min-width: 0;
    padding: 0 {pad_btn_h}px;
    border-radius: 6px;
    background-color: transparent;
    color: var(--secondary);
    font-family: "Adwaita Mono", monospace;
    font-size: {f_pill};
    font-weight: 600;
}}

button.speed-choice:hover {{
    background-color: alpha(var(--ink), 0.08);
    color: var(--ink);
}}

button.speed-choice.active {{
    background-color: alpha(var(--focus), 0.14);
    color: var(--focus);
}}

button.recent-btn {{
    background-image: none;
    box-shadow: none;
    border: none;
    border-radius: 7px;
    padding: 6px 10px;
    min-height: 0;
    background-color: alpha(var(--ink), 0.03);
    color: var(--secondary);
    font-size: {f_pill};
    font-weight: 600;
}}

button.recent-btn:hover {{
    background-color: alpha(var(--focus), 0.14);
    color: var(--ink);
}}

button.osd-icon-btn:disabled, scale.seek-bar:disabled {{
    color: var(--quiet);
    opacity: 0.65;
}}
menubutton.vp-speed.looping > button {{
    background-color: alpha(var(--focus), 0.20);
    color: var(--focus);
}}
button.osd-icon-btn:focus-visible, button.vp-btn:focus-visible, button.speed-choice:focus-visible,
menubutton.vp-speed > button:focus-visible, button.recent-btn:focus-visible {{
    outline: 2px solid var(--focus);
    outline-offset: -2px;
}}
.osd-bar.error-banner {{
    background-color: var(--alert);
    border-color: alpha(var(--danger), 0.5);
    color: var(--ink);
    padding: {pad_btn_h}px;
}}
.osd-bar {{
    background-color: var(--surface);
    border-radius: 11px;
    border: 1.5px solid alpha(var(--muted), 0.18);
    padding: 5px 10px;
}}

button.vp-win-ctrl-btn {{
    padding: 0;
    margin: 0;
    min-width: {hdr_btn_h}px;
    min-height: {hdr_btn_h}px;
    background: transparent;
    border: none;
    box-shadow: none;
}}

button.vp-win-ctrl-btn:hover,
button.vp-win-ctrl-btn:active,
button.vp-win-ctrl-btn:focus {{
    background: transparent;
    border: none;
    box-shadow: none;
}}

.hud-pill {{
    background-color: var(--surface);
    border-radius: 9px;
    border: 1px solid alpha(var(--positive), 0.24);
    padding: 8px 12px;
    font-family: "Adwaita Mono", monospace;
    font-size: {f_hud};
    font-weight: 600;
    color: var(--ink);
}}

.mono-stat {{
    font-family: "Adwaita Mono", monospace;
    font-variant-numeric: tabular-nums;
    font-size: {f_pill};
    font-weight: 700;
    color: var(--ink);
}}

.win-sep {{
    background-color: alpha(var(--muted), 0.16);
    min-width: 1px;
    min-height: 14px;
}}

scale.seek-bar {{
    padding: 0 {pad_btn_h}px;
    min-height: {hdr_btn_h}px;
}}

scale.seek-bar trough {{
    background-color: alpha(var(--muted), 0.26);
    border-radius: 999px;
    min-height: {track}px;
}}

scale.seek-bar highlight {{
    background-color: var(--focus);
    border-radius: 999px;
    min-height: {track}px;
}}

scale.seek-bar slider {{
    background-color: #FFFFFF;
    border: 2px solid var(--focus);
    border-radius: 999px;
    min-width: {core}px;
    min-height: {core}px;
    margin: -{inset}px;
    box-shadow: 0 0 0 0 alpha(var(--focus), 0);
    transition: box-shadow 120ms ease, background-color 120ms ease;
}}

scale.seek-bar slider:hover {{
    background-color: #FFFFFF;
    box-shadow: 0 0 0 3px alpha(var(--focus), 0.28);
}}

scale.vol-bar {{
    padding: 0 {pad_btn_h}px;
    min-height: {hdr_btn_h}px;
}}

scale.vol-bar trough {{
    background-color: alpha(var(--muted), 0.24);
    border-radius: 999px;
    min-height: {track}px;
}}

scale.vol-bar highlight {{
    background-color: var(--focus);
    border-radius: 999px;
    min-height: {track}px;
}}

scale.vol-bar slider {{
    background-color: #FFFFFF;
    border: 2px solid var(--focus);
    border-radius: 999px;
    min-width: {core}px;
    min-height: {core}px;
    margin: -{inset}px;
    box-shadow: 0 0 0 0 alpha(var(--focus), 0);
    transition: box-shadow 120ms ease, background-color 120ms ease;
}}

scale.vol-bar slider:hover {{
    background-color: #FFFFFF;
    box-shadow: 0 0 0 3px alpha(var(--focus), 0.28);
}}

scrollbar slider {{
    background-color: var(--quiet);
    border-radius: 6px;
    min-width: 6px;
    min-height: 28px;
}}

scrollbar slider:hover {{
    background-color: var(--focus);
}}
"#,
        px_4 = px(4.0),
        px_8 = px(8.0),
    )
}
