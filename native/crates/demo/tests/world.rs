//! The demo's world against the one the TypeScript builds.

mod common;

use common::{NOW, chat_json, digest, golden, plain, world_json};
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use snowdrop_demo::{Bulk, World, WorldOptions};

fn world(input: &Value) -> World {
    let number = |key: &str| input[key].as_i64().expect("a number");
    let bulk = input["bulk"].as_u64();
    World::new(&WorldOptions {
        seed: u32::try_from(number("seed")).expect("a seed"),
        now: number("now"),
        zone: TimeZone::UTC,
        bulk: bulk.map(|n| Bulk {
            messages: usize::try_from(n).expect("small"),
        }),
    })
}

#[test]
fn the_world_is_the_typescripts() {
    let row = &golden("world")[0];
    let world = world(&row["input"]);
    let mut wanted = row["output"].clone();
    let chats = wanted["chats"].take();
    let chats = chats.as_array().expect("a list");
    assert_eq!(world.chats.len(), chats.len());
    for (chat, wanted) in world.chats.values().zip(chats) {
        let chat = plain(chat_json(chat));
        let id = &chat["conversation"]["id"];
        let messages = chat["history"].as_array().expect("a list");
        for (i, message) in messages.iter().enumerate() {
            assert_eq!(*message, wanted["history"][i], "message {i} of {id}");
        }
        assert_eq!(chat, *wanted);
    }
    let mut rest = world_json(&world);
    rest["chats"] = Value::Null;
    assert_eq!(plain(rest), wanted);
}

#[test]
fn so_are_worlds_of_other_seeds_and_times() {
    let rows = golden("worlds");
    assert_eq!(rows.len(), 28);
    for row in rows {
        let world = world(&row["input"]);
        let mut rest = world_json(&world);
        rest.as_object_mut().expect("an object").remove("chats");
        let chats: Vec<String> = world
            .chats
            .values()
            .map(|chat| digest(&plain(chat_json(chat)).to_string()))
            .collect();
        let got = json!({ "rest": digest(&plain(rest).to_string()), "chats": chats });
        assert_eq!(got, row["output"], "{}", row["input"]);
    }
}

#[test]
fn who_there_is_does_not_depend_on_the_time() {
    let at = |now: i64| world(&json!({ "seed": 42, "now": now }));
    let (one, other) = (at(NOW), at(NOW + 3 * 86_400_000 + 12_345));
    assert!(one.contacts.keys().eq(other.contacts.keys()));
    assert!(one.chats.keys().eq(other.chats.keys()));
}

#[test]
fn it_goes_by_the_days_of_its_time_zone() {
    let zone = TimeZone::get("Asia/Tokyo").expect("known");
    let options = |zone| WorldOptions {
        seed: 42,
        now: NOW,
        zone,
        bulk: None,
    };
    let [utc, tokyo] = [TimeZone::UTC, zone].map(|zone| World::new(&options(zone)));
    let first = |world: &World| world.chats[0].history[0].clone();
    let apart = first(&utc).sent_at - first(&tokyo).sent_at;
    // At half past midnight in Tokyo the day is yet to begin, so the script starts a day earlier.
    assert_eq!(apart, 9 * 3_600_000);
    let all = tokyo.chats.values().flat_map(|c| &c.history);
    assert!(all.into_iter().all(|m| m.sent_at < NOW));
}
