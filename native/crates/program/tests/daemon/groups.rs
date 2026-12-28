//! Groups: what we change in one of ours reaches its members and the server, and what others change
//! in theirs reaches us.

use serde_json::{Value, json};
use snowdrop_journey::{App, Button, Key, Modifiers, Node};

use crate::common::{key, press, texts};
use crate::steps::{
    COMPOSER, answer, choose, closed, digits, open_titled, photo_is_picked, row, row_of,
    select_all, shows, tells,
};
use crate::world::{Contact, World, until};

const TITLE: &str = ".modal-header .title";
const FIELD: &str = ".modal .input";
const PEOPLE: &str = ".modal .people-row .title";
const MEMBERS: &str = ".members .member-name";
const CHAT: &str = ".chat-title-text";
const NAME: &str = "Weekend plans";

fn has_focus(all: &[Node]) -> bool {
    all.iter().any(|one| one.focused)
}

fn titled(app: &mut App<'_>, title: &str) {
    app.wait_until(TITLE, |titles| texts(titles) == [title]);
}

/// Ticks this person in the open dialog.
fn pick(app: &mut App<'_>, who: &Contact) {
    let is_it = |one: &&Node| {
        let name = one.text.as_deref();
        name.is_some_and(|name| digits(name) == digits(&who.number))
    };
    let all = app.wait_until(PEOPLE, |all| all.iter().any(|one| is_it(&one)));
    app.click_on(all.iter().find(is_it).unwrap(), Button::Left)
        .unwrap();
}

/// Makes the group with these people, each of whom wrote to us once, and is in it then.
fn make(app: &mut App<'_>, people: &[&Contact]) {
    for person in people {
        person.says("hi");
    }
    for person in people {
        row_of(app, person);
    }
    app.display.key('n', Modifiers::CTRL).unwrap();
    app.wait_until(".palette-input", has_focus);
    key(app, Key::ENTER);
    titled(app, "New group");
    for person in people {
        pick(app, person);
    }
    answer(app, "Next");
    titled(app, "Name this group");
    app.wait_until(FIELD, has_focus);
    app.display.type_text(NAME).unwrap();
    answer(app, "Create group");
    closed(app);
    app.wait_until(CHAT, |title| texts(title) == [NAME]);
}

/// Opens a dialog about the open group.
fn about(app: &mut App<'_>, label: &str) {
    app.click(".chat-title").unwrap();
    press(app, ".about-chat .button .", label);
}

/// What its members and the server know of the group we made.
struct Ours<'a> {
    world: &'a World,
    ada: Contact<'a>,
    bo: Contact<'a>,
    key: Value,
}

impl<'a> Ours<'a> {
    fn new(world: &'a World) -> (Self, App<'a>) {
        let (ada, bo) = (world.contact(), world.contact());
        world.has_profile();
        let mut app = world.open();
        make(&mut app, &[&ada, &bo]);
        let key = ada.gets("group", |_| true)["group"].clone();
        bo.gets("group", |one| one["group"] == key);
        (
            Self {
                world,
                ada,
                bo,
                key,
            },
            app,
        )
    }

    /// Waits until the server holds a group like this.
    #[track_caller]
    fn is_there(&self, what: &str, is_so: impl Fn(&Value) -> bool) {
        let asked = json!({ "cmd": "group_state", "master_key": self.key });
        let is_there = || is_so(&self.world.signal(&asked)).then_some(());
        until(&format!("the group to {what}"), is_there);
    }
}

/// Waits until they were sent one more message about a group than before.
#[track_caller]
fn hears_more(who: &Contact, before: usize) {
    let more = || (who.sent("group").len() > before).then_some(());
    until("a member to be told of it", more);
}

#[test]
fn a_group_we_make_opens_and_its_members_are_sent_the_group() {
    let world = World::new();
    let (_ours, mut app) = Ours::new(&world);
    row(&mut app, |title| title == NAME);
    app.wait_for(COMPOSER);
}

#[test]
fn renaming_a_group_we_made_shows_the_new_name_and_tells_the_members() {
    let world = World::new();
    let (ours, mut app) = Ours::new(&world);
    let before = ours.ada.sent("group").len();
    about(&mut app, "Edit group");
    app.wait_until(FIELD, has_focus);
    select_all(&app);
    app.display.type_text("Weekend trip").unwrap();
    answer(&mut app, "Save");
    closed(&mut app);
    app.wait_until(CHAT, |title| texts(title) == ["Weekend trip"]);
    row(&mut app, |title| title == "Weekend trip");
    ours.is_there("have its new name", |group| {
        group["title"] == "Weekend trip"
    });
    hears_more(&ours.ada, before);
}

/// Opens the menu of this member, from the keyboard.
fn member_menu(app: &mut App<'_>, who: &Contact) {
    let is_it = |one: &&Node| {
        let name = one.text.as_deref();
        name.is_some_and(|name| digits(name) == digits(&who.number))
    };
    let all = app.wait_until(MEMBERS, |all| all.iter().any(|one| is_it(&one)));
    app.click_on(all.iter().find(is_it).unwrap(), Button::Right)
        .unwrap();
}

fn lists(app: &mut App<'_>, people: &[&Contact]) {
    app.wait_until(MEMBERS, |all| {
        let listed: Vec<_> = texts(all).into_iter().map(digits).collect();
        let is_listed = |who: &&Contact| listed.contains(&digits(&who.number));
        // And ourselves.
        all.len() == people.len() + 1 && people.iter().all(is_listed)
    });
}

#[test]
fn adding_and_removing_a_member_of_a_group_we_made_reaches_the_group() {
    let world = World::new();
    let cy = world.contact();
    let (ours, mut app) = Ours::new(&world);
    let (ada, bo) = (&ours.ada, &ours.bo);
    lists(&mut app, &[ada, bo]);
    cy.says("hi");
    row_of(&mut app, &cy);
    about(&mut app, "Add members");
    titled(&mut app, "Add members");
    pick(&mut app, &cy);
    answer(&mut app, "Add 1 member");
    closed(&mut app);
    lists(&mut app, &[ada, bo, &cy]);
    cy.gets("group", |one| one["group"] == ours.key);

    let told = [ada, bo, &cy].map(|who| (who, who.sent("group").len()));
    member_menu(&mut app, ada);
    choose(&mut app, "Remove from group");
    answer(&mut app, "Remove from group");
    lists(&mut app, &[bo, &cy]);
    // The one who was removed is told, too.
    for (who, before) in told {
        hears_more(who, before);
    }
}

#[test]
fn leaving_a_group_we_made_tells_the_members_and_closes_the_chat_for_sending() {
    let world = World::new();
    let (ours, mut app) = Ours::new(&world);
    let before = ours.ada.sent("group").len();
    about(&mut app, "Leave group");
    // Someone has to take over.
    pick(&mut app, &ours.ada);
    answer(&mut app, "Leave group");
    closed(&mut app);
    hears_more(&ours.ada, before);
    app.wait_until(COMPOSER, <[Node]>::is_empty);
    ours.is_there("have a new admin", |group| {
        group["admins"] == json!([ours.ada.id])
    });
}

#[test]
fn a_photo_chosen_for_a_group_we_made_is_set_on_the_group() {
    let world = World::new();
    let (ours, mut app) = Ours::new(&world);
    let before = ours.ada.sent("group").len();
    world.computer.has_picture("group.png");
    about(&mut app, "Edit group");
    app.wait_until(FIELD, has_focus);
    app.click(".group-photo .button").unwrap();
    photo_is_picked(&mut app);
    answer(&mut app, "Save");
    closed(&mut app);
    ours.is_there("have a photo", |group| group["avatar"] == true);
    hears_more(&ours.ada, before);
    app.wait_until(".sd-conversation-row .image.data-shown", |all| {
        all.len() == 1
    });
}

#[test]
fn making_a_member_an_admin_is_set_on_the_group() {
    let world = World::new();
    let (ours, mut app) = Ours::new(&world);
    member_menu(&mut app, &ours.ada);
    choose(&mut app, "Make admin");
    answer(&mut app, "Make admin");
    closed(&mut app);
    ours.is_there("have two admins", |group| {
        let admins = group["admins"].as_array().unwrap();
        admins.len() == 2 && admins.contains(&json!(ours.ada.id))
    });
    app.wait_until(".members-heading", |all| {
        texts(all).iter().any(|text| text.contains('2'))
    });
}

#[test]
fn letting_only_admins_send_in_a_group_we_made_is_set_on_the_group() {
    let world = World::new();
    let (ours, mut app) = Ours::new(&world);
    about(&mut app, "Permissions");
    let rules = app.wait_until(".modal .select", |all| all.len() == 3);
    app.click_on(&rules[2], Button::Left).unwrap();
    app.wait_until(".select .", |all| texts(all).contains(&"Only admins"));
    key(&app, Key::DOWN);
    key(&app, Key::ENTER);
    ours.is_there("take messages from admins only", |group| {
        group["announcements_only"] == true
    });
    app.wait_until(".modal .select.data-busy", <[Node]>::is_empty);
    key(&app, Key::ESCAPE);
    closed(&mut app);
    // We are one.
    app.wait_for(COMPOSER);
}

#[test]
fn a_group_where_only_admins_may_send_takes_no_message_from_us() {
    let world = World::new();
    let ada = world.contact();
    let club = world.group("Book club", &ada, &[]);
    let mut app = world.open();
    club.says(&ada, "welcome");
    open_titled(&mut app, "Book club");
    shows(&mut app, "welcome");
    club.edit(&ada, "announcements_only", json!({ "on": true }));
    app.wait_until(COMPOSER, <[Node]>::is_empty);
    app.wait_until(".sd-chat .", |all| {
        texts(all)
            .iter()
            .any(|text| text.contains("Only admins can send messages"))
    });
    club.edit(&ada, "announcements_only", json!({ "on": false }));
    app.wait_for(COMPOSER);
}

#[test]
fn turning_the_group_link_on_and_off_is_set_on_the_group() {
    let world = World::new();
    let (ours, mut app) = Ours::new(&world);
    about(&mut app, "Group link");
    titled(&mut app, "Group link");
    app.click(".modal .switch-row").unwrap();
    ours.is_there("have a link", |group| group["link"] == true);
    app.wait_until(
        ".modal .link-text",
        |link| matches!(texts(link)[..], [link] if link.starts_with("https://signal.group/#")),
    );
    app.wait_until(".modal .switch-row", |all| all[0].enabled);
    app.click(".modal .switch-row").unwrap();
    ours.is_there("have no link", |group| group["link"] == false);
    app.wait_until(".modal .link-text", <[Node]>::is_empty);
}

#[test]
fn a_member_added_and_one_removed_by_someone_else_show_in_the_member_list() {
    let world = World::new();
    let (ada, bo, cy) = (world.contact(), world.contact(), world.contact());
    let club = world.group("Book club", &ada, &[&bo]);
    let mut app = world.open();
    club.says(&ada, "welcome");
    open_titled(&mut app, "Book club");
    lists(&mut app, &[&ada, &bo]);
    club.edit(&ada, "add_member", json!({ "member": cy.n }));
    lists(&mut app, &[&ada, &bo, &cy]);
    tells(&mut app, "joined the group");
    club.edit(&ada, "remove_member", json!({ "member": bo.n }));
    lists(&mut app, &[&ada, &cy]);
}

#[test]
fn a_picture_a_member_gives_a_group_shows_on_its_row() {
    let world = World::new();
    let ada = world.contact();
    world.has_profile();
    let club = world.group("Book club", &ada, &[]);
    let mut app = world.open();
    club.says(&ada, "welcome");
    row(&mut app, |title| title == "Book club");
    club.edit(&ada, "picture", json!({ "data": crate::world::picture() }));
    app.wait_until(".sd-conversation-row .image.data-shown", |all| {
        all.len() == 1
    });
}
