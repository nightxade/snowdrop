//! Settings, their tiers and the privacy rule, against what the TypeScript does.

mod common;

use std::rc::Rc;

use serde::Deserialize;
use snowdrop_core::backend::PhonePrivacy;
use snowdrop_core::records::{Json, MemoryRecords, Schema, encode, load};
use snowdrop_core::store::Store;
use snowdrop_core::stores::privacy::{PhonePrivacyState, effective_privacy};
use snowdrop_core::stores::settings::{Behaviour, NotificationMode, Settings, SettingsSchema};
use snowdrop_core::stores::settings_tiers::{
    PrivateSettingsSchema, SETTINGS_TIERS, Shape, Tier, merge, split, step_zoom_setting, tier_of,
};
use snowdrop_core::stores::ui::Ui;
use snowdrop_theme::ThemeKind;
use snowdrop_theme::custom::CustomTheme;
use snowdrop_theme::engine::{ReducedMotion, Shell};
use snowdrop_theme::zoom::Direction;

/// Which fields an operation carries depends on its `op`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Op {
    #[serde(rename = "op")]
    kind: String,
    id: String,
    keys: Option<String>,
    plugin: String,
    on: bool,
    key: String,
    value: Option<Json>,
    keep: Vec<String>,
    css: String,
    name: String,
    light: bool,
    account: Option<String>,
    direction: i8,
}

fn theme(id: &str, name: &str, light: bool) -> CustomTheme {
    CustomTheme {
        id: id.to_owned(),
        name: name.to_owned(),
        kind: if light {
            ThemeKind::Light
        } else {
            ThemeKind::Dark
        },
        tokens: vec![("accent".to_owned(), "#112233".to_owned())],
        css: String::new(),
    }
}

fn apply(settings: &Store<Settings>, ui: &Store<Ui>, o: &Op) {
    if o.kind == "zoom" {
        let direction = match o.direction {
            1 => Some(Direction::In),
            -1 => Some(Direction::Out),
            _ => None,
        };
        step_zoom_setting(settings, ui, direction);
        return;
    }
    settings.update(|s| match o.kind.as_str() {
        "keybind" => s.set_keybind(&o.id, o.keys.as_deref()),
        "enable" => s.set_plugin_enabled(&o.plugin, o.on),
        "setting" => {
            let value = o.value.clone().unwrap_or_default();
            s.set_plugin_setting(&o.plugin, &o.key, value);
        }
        "resetPlugin" => {
            let keep: Vec<&str> = o.keep.iter().map(String::as_str).collect();
            s.reset_plugin_settings(&o.plugin, &keep);
        }
        "css" => o.css.clone_into(&mut s.custom_css),
        "saveTheme" => s.save_custom_theme(theme(&o.id, &o.name, o.light)),
        "removeTheme" => s.remove_custom_theme(&o.id),
        "useTheme" => {
            o.id.clone_into(&mut s.appearance.theme_id);
            s.appearance.saturation = 0.5;
        }
        "resetKeybinds" => s.reset_keybinds(),
        "reset" => s.reset(),
        "access" => {
            s.appearance.reduced_motion = if o.on {
                ReducedMotion::On
            } else {
                ReducedMotion::Off
            };
            s.appearance.strong_focus = o.on;
            s.appearance.large_targets = o.on;
            s.appearance.shell = Shell::Tui;
        }
        "privacy" => {
            s.behaviour.send_read_receipts = o.on;
            s.behaviour.link_previews = o.on;
            s.notifications.enabled = o.on;
            s.notifications.mode = NotificationMode::Mentions;
        }
        "connect" => {
            s.connection.backend = Some("mock".to_owned());
            s.connection.account.clone_from(&o.account);
        }
        other => panic!("unknown operation {other}"),
    });
}

#[derive(Debug, PartialEq, Deserialize)]
struct After {
    written: String,
    private: String,
    zoom: Option<u32>,
}

#[test]
fn settings_change_and_are_written_as_the_typescript_does() {
    common::replay("stores_settings", |run: &Vec<Op>| {
        let settings = Store::new(Settings::default());
        let ui = Store::new(Ui::default());
        run.iter()
            .map(|o| {
                apply(&settings, &ui, o);
                let s = settings.get();
                let schema = PrivateSettingsSchema::default();
                let zoom = ui.get().zoom_notice().map(|z| z.percent);
                After {
                    written: encode(&SettingsSchema::default(), &s),
                    private: schema.write(&s).to_string(),
                    zoom,
                }
            })
            .collect::<Vec<_>>()
    });
}

fn read(raw: &str) -> Settings {
    let schema = SettingsSchema::default();
    let records = MemoryRecords::from([(schema.key(), raw)]);
    load(&records, &schema).data
}

#[test]
fn stored_settings_load_as_the_typescript_does() {
    common::replay("stores_settings_load", |raw: &String| {
        encode(&SettingsSchema::default(), &read(raw))
    });
}

#[derive(Debug, Deserialize)]
struct Privacy {
    behaviour: [bool; 4],
    status: String,
    phone: [Option<bool>; 3],
}

#[test]
fn privacy_is_decided_as_the_typescript_does() {
    common::replay("stores_privacy", |case: &Privacy| {
        let [send_read, send_typing, show_read, previews] = case.behaviour;
        let behaviour = Behaviour {
            send_read_receipts: send_read,
            send_typing_indicators: send_typing,
            show_read_receipts: show_read,
            link_previews: previews,
            ..Behaviour::default()
        };
        let [read_receipts, typing_indicators, link_previews] = case.phone;
        let phone = match case.status.as_str() {
            "pending" => PhonePrivacyState::Pending,
            "ready" => PhonePrivacyState::Ready(PhonePrivacy {
                read_receipts,
                typing_indicators,
                link_previews,
                sealed_sender_indicators: None,
            }),
            _ => PhonePrivacyState::Unsupported,
        };
        let e = effective_privacy(&behaviour, phone);
        [
            e.send_read_receipts,
            e.send_typing_indicators,
            e.link_previews,
            e.show_read_receipts,
            e.from_phone.read_receipts,
            e.from_phone.typing_indicators,
            e.from_phone.link_previews,
            e.settled,
        ]
    });
}

#[derive(Debug, PartialEq, Deserialize)]
struct Tiers {
    entries: Vec<(String, String, String, String)>,
    tiers: Vec<(String, String)>,
}

fn tier_name(tier: Tier) -> String {
    match tier {
        Tier::Config => "config",
        Tier::Private => "private",
    }
    .to_owned()
}

fn shape_name(shape: Shape) -> String {
    let name = match shape {
        Shape::Boolean => "boolean",
        Shape::Enum => "enum",
        Shape::Number => "number",
        Shape::HexColour => "hex-colour",
        Shape::ThemeId => "theme-id",
        Shape::Css => "css",
        Shape::KeybindMap => "keybind-map",
        Shape::ThemeSet => "theme-set",
        Shape::Text => "text",
        Shape::Account => "account",
        Shape::Url => "url",
        Shape::Path => "path",
        Shape::PluginSettings => "plugin-settings",
        Shape::IdMap => "id-map",
    };
    name.to_owned()
}

#[test]
fn settings_are_classified_as_the_typescript_does() {
    let recorded = include_str!("golden/stores_tiers.json");
    let cases: serde_json::Value = serde_json::from_str(recorded).expect("a golden file");
    let paths: Vec<String> = cases[0]["output"]["tiers"]
        .as_array()
        .expect("paths")
        .iter()
        .map(|p| p[0].as_str().expect("a path").to_owned())
        .collect();
    common::replay("stores_tiers", |(): &()| Tiers {
        entries: SETTINGS_TIERS
            .iter()
            .map(|e| {
                (
                    e.path.to_owned(),
                    tier_name(e.tier),
                    shape_name(e.shape),
                    e.reason.to_owned(),
                )
            })
            .collect(),
        tiers: paths
            .iter()
            .map(|p| (p.clone(), tier_name(tier_of(p))))
            .collect(),
    });
}

/// Every leaf of the record; keys that are data are one wildcard each.
fn leaves(value: &Json, path: &str, into: &mut Vec<String>) {
    match value.as_object() {
        _ if path == "keybinds" => into.push(path.to_owned()),
        Some(object) if path == "plugins" => {
            for entry in object.values() {
                let fields = entry.as_object().into_iter().flat_map(|e| e.keys());
                into.extend(fields.map(|k| format!("plugins.*.{k}")));
            }
        }
        Some(object) => {
            for (key, child) in object {
                let dot = if path.is_empty() { "" } else { "." };
                leaves(child, &format!("{path}{dot}{key}"), into);
            }
        }
        None => into.push(path.to_owned()),
    }
}

#[test]
fn every_setting_written_is_classified_and_every_entry_is_written() {
    let mut s = Settings::default();
    s.set_plugin_enabled("keyword-alerts", true);
    let mut written = Vec::new();
    leaves(&SettingsSchema::default().write(&s), "", &mut written);
    written.sort();
    written.dedup();
    let mut listed: Vec<String> = SETTINGS_TIERS.iter().map(|e| e.path.to_owned()).collect();
    listed.sort();
    assert_eq!(written, listed);
}

#[test]
fn nothing_identifying_is_in_the_config_tier() {
    for e in SETTINGS_TIERS {
        assert!(
            e.tier == Tier::Private || !e.shape.can_hold_identifying_data(),
            "{}",
            e.path
        );
    }
}

#[test]
fn split_settings_merge_back() {
    common::replay("stores_tiers_split", |raw: &String| {
        let (config, private) = split(read(raw));
        encode(&SettingsSchema::default(), &merge(config, private))
    });
}

#[test]
fn a_backend_this_build_lacks_reads_as_none_chosen() {
    let schema = SettingsSchema::new(Rc::new(|kind| kind == "mock"));
    let data = |kind: &str| {
        Json::parse(&format!(r#"{{"connection":{{"backend":"{kind}"}}}}"#)).expect("JSON")
    };
    assert_eq!(
        schema.read(&data("mock")).connection.backend.as_deref(),
        Some("mock")
    );
    assert_eq!(schema.read(&data("signal-cli")).connection.backend, None);
}

#[test]
fn debug_output_shows_no_setting() {
    let mut s = Settings::default();
    s.connection.account = Some("+15550100".to_owned());
    s.set_plugin_setting("keyword-alerts", "words", Json::from("dinner"));
    let (config, private) = split(s.clone());
    let text = format!("{s:?} {config:?} {private:?}");
    assert!(!text.contains("555") && !text.contains("dinner"), "{text}");
}
