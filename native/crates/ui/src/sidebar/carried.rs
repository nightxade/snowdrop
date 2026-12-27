//! A chat that is dragged: onto a space or Home in the rail, or to a place in a category.

use gtk::graphene::Point;
use gtk::prelude::*;
use snowdrop_domain::ConversationId;
use snowdrop_view::dropped::{drop_in_category, drop_on_place};

use crate::context::Context;
use crate::drag::Carried;
use crate::style::Mark;

pub struct Chat {
    context: Context,
    id: ConversationId,
    row: gtk::Overlay,
}

impl Chat {
    pub fn new(context: &Context, chat: &ConversationId, row: &gtk::Overlay) -> Self {
        Self {
            context: context.clone(),
            id: chat.clone(),
            row: row.clone(),
        }
    }
}

impl Carried for Chat {
    fn shown(&self) -> gtk::Widget {
        self.row.clone().upcast()
    }

    fn scrolls(&self) -> Vec<gtk::ScrolledWindow> {
        let lists = [self.context.rail.scroller(), self.context.chats.scroller()];
        lists.into_iter().flatten().collect()
    }

    fn over(&self, at: Point) {
        // The picture was taken.
        self.row.mark("dragging", true);
        self.context.rail.show_drop(Some(at));
        self.context.chats.show_drop(Some(at));
    }

    fn end(&self, dropped: Option<Point>) {
        self.row.mark("dragging", false);
        let Context {
            app, rail, chats, ..
        } = &self.context;
        let place = rail.show_drop(dropped);
        let landing = chats.show_drop(dropped);
        rail.show_drop(None);
        chats.show_drop(None);
        if let Some(place) = place {
            drop_on_place(app, &self.id, &place);
        } else if let Some(landing) = landing {
            let (category, at) = (&landing.category, landing.at);
            drop_in_category(app, &self.id, category, &landing.shown, at);
        }
    }
}
