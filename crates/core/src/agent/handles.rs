//! Short handles for the nodes an agent sees (lesson kept from tripsmith):
//! `s2` a stop in route order, `d5` a day in trip order, `d5i3` a plan in
//! its day's order, `i4` an idea. Handles are made fresh for every context
//! and only mean something together with it; ids never reach a prompt.

use std::collections::HashMap;

use super::IdeaBrief;
use crate::trip::{Id, Trip};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Node {
    Stop,
    Day,
    Item,
    Idea,
}

#[derive(Debug, Clone, Default)]
pub struct Handles {
    to_id: HashMap<String, (Node, Id)>,
    of: HashMap<Id, String>,
}

impl Handles {
    pub fn new(trip: &Trip, ideas: &[IdeaBrief]) -> Handles {
        let mut h = Handles::default();
        for (n, s) in trip.route().iter().enumerate() {
            h.put(format!("s{}", n + 1), Node::Stop, s.id);
        }
        for (n, d) in trip.ordered_days().iter().enumerate() {
            h.put(format!("d{}", n + 1), Node::Day, d.id);
            for (m, i) in trip.day_items(d.id).iter().enumerate() {
                h.put(format!("d{}i{}", n + 1, m + 1), Node::Item, i.id);
            }
        }
        for (n, i) in ideas.iter().enumerate() {
            h.put(format!("i{}", n + 1), Node::Idea, i.id);
        }
        h
    }

    fn put(&mut self, handle: String, node: Node, id: Id) {
        self.of.insert(id, handle.clone());
        self.to_id.insert(handle, (node, id));
    }

    pub fn of(&self, id: Id) -> Option<&str> {
        self.of.get(&id).map(String::as_str)
    }

    /// The id behind a handle of the wanted kind; the agent's spelling is
    /// forgiven (case, spaces, a leading `#`).
    pub fn get(&self, handle: &str, want: Node) -> Option<Id> {
        let key: String = handle.trim().trim_start_matches('#').to_ascii_lowercase();
        match self.to_id.get(&key) {
            Some((node, id)) if *node == want => Some(*id),
            _ => None,
        }
    }

    pub fn len(&self) -> usize {
        self.to_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.to_id.is_empty()
    }
}
