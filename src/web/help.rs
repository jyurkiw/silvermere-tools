//! The Help tab: the game's help topics (`help_topics`) and its social actions (`actions`,
//! with their `action_texts`).
//!
//! A topic is words (what a player types after HELP) and text. The text is shown as the game
//! shows it: its colour codes are ANSI escapes, played through [`super::ansi::render`] into
//! coloured spans, never sent to the page raw. The server keeps `{talk_char}` and
//! `{yell_char}` in the stored text for its configured characters; they're filled in with
//! the defaults (`.` and `"`), as `load_help` does for the assets file.
//!
//! A social action is a verb with up to eleven texts, one for each (target, who sees it)
//! pair. A text's `%s` is replaced by a name when the action is played.
//!
//! Ids: a topic's is its row number, a social action's is `s` and its row number.

use std::collections::HashMap;

use serde_json::{Value, json};
use silvermere_text::strip_ansi_str;
use silvermere_types::flags::ActionTargets;

use super::ansi;
use super::world::World;

/// The topic the help file ends with; not a topic.
const END_MARK: &str = "Help ?";

/// What each slot of an action's texts is.
const SLOTS: [&str; 11] = [
    "No target: you see",
    "No target: the room sees",
    "On a player: you see",
    "On a player: the target sees",
    "On a player: the room sees",
    "On a monster: you see",
    "On a monster: the room sees",
    "On an inventory item: you see",
    "On an inventory item: the room sees",
    "On a floor item: you see",
    "On a floor item: the room sees",
];

/// Stored help text as the player sees it: the talk and yell characters filled in, and line
/// breaks as `\r` alone (the screen player breaks on both, so `\r\n` would double up).
pub fn shown(text: &str) -> String {
    text.replace("{talk_char}", ".")
        .replace("{yell_char}", "\"")
        .replace("{{", "{")
        .replace("}}", "}")
        .replace("\r\n", "\r")
}

/// A line of `text` holding `q` (any case), with its colours stripped and cut short.
fn snippet(text: &str, q: &str) -> String {
    let plain = strip_ansi_str(&shown(text));
    let line = plain
        .split(['\r', '\n'])
        .find(|l| l.to_lowercase().contains(q))
        .unwrap_or("");
    let line = line.trim();
    match line.char_indices().nth(90) {
        Some((i, _)) => format!("{}…", &line[..i]),
        None => line.to_string(),
    }
}

/// How `words` and `text` match `q` (already trimmed and lower case): 0 the words, 1 the
/// text, `None` neither. An empty `q` matches everything as 0.
fn rank(words: &str, text: &str, q: &str) -> Option<u8> {
    if q.is_empty() || words.to_lowercase().contains(q) {
        Some(0)
    } else if text.to_lowercase().contains(q) {
        Some(1)
    } else {
        None
    }
}

/// The targets an action takes, by name.
fn target_names(bits: i64) -> Vec<&'static str> {
    let t = ActionTargets::from_bits_truncate(u16::try_from(bits).unwrap_or(0));
    [
        (ActionTargets::SINGLE, "nobody"),
        (ActionTargets::USER, "a player"),
        (ActionTargets::MONSTER, "a monster"),
        (ActionTargets::INVENTORY, "an inventory item"),
        (ActionTargets::FLOOR, "a floor item"),
    ]
    .into_iter()
    .filter(|(b, _)| t.contains(*b))
    .map(|(_, n)| n)
    .collect()
}

impl World {
    /// The texts of social action `id`, by slot.
    fn action_text(&self, id: i64) -> Vec<(i64, &str)> {
        self.action_texts_of
            .get(&id)
            .into_iter()
            .flatten()
            .map(|&i| {
                let r = self.action_texts.row(i);
                (r.i("slot"), r.s("text"))
            })
            .collect()
    }

    /// `GET /api/help?section=&q=`: the topics (or, with `section=socials`, the social
    /// actions) whose words contain `q`, then those whose text does. Each row: `id`, `name`,
    /// `rank` (0 words, 1 text), `match` ("" with no `q`), and a `hint`.
    pub fn help_list(&self, q: &HashMap<String, String>) -> Value {
        let needle = q
            .get("q")
            .map_or(String::new(), |q| q.trim().to_lowercase());
        let socials = q.get("section").is_some_and(|s| s == "socials");
        let mut rows: Vec<(u8, String, Value)> = Vec::new();
        if socials {
            for a in self.actions.iter() {
                let id = a.i("id");
                let name = a.s("name");
                let texts = self.action_text(id).iter().map(|t| t.1).collect::<Vec<_>>();
                let joined = texts.join("\n");
                let Some(rank) = rank(name, &joined, &needle) else {
                    continue;
                };
                let hint = if rank == 1 {
                    snippet(&joined, &needle)
                } else {
                    target_names(a.i("targets")).join(", ")
                };
                rows.push((
                    rank,
                    name.to_lowercase(),
                    json!({"id": format!("s{id}"), "name": name, "rank": rank,
                           "match": match_name(rank, &needle), "hint": hint}),
                ));
            }
        } else {
            for t in self.help_topics.iter().filter(|t| t.s("words") != END_MARK) {
                let (words, text) = (t.s("words"), t.s("text"));
                let Some(rank) = rank(words, text, &needle) else {
                    continue;
                };
                let hint = if rank == 1 {
                    snippet(text, &needle)
                } else {
                    String::new()
                };
                rows.push((
                    rank,
                    words.to_lowercase(),
                    json!({"id": t.i("id"), "name": words, "rank": rank,
                           "match": match_name(rank, &needle), "hint": hint}),
                ));
            }
        }
        rows.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        rows.into_iter().map(|r| r.2).collect()
    }

    /// `GET /api/help/{id}`: a topic (`12`) or a social action (`s12`).
    pub fn help(&self, id: &str) -> Option<Value> {
        if let Some(n) = id.strip_prefix('s') {
            return self.social(n.parse().ok()?);
        }
        let t = self.help_topics.row(*self.help_ix.get(&id.parse().ok()?)?);
        if t.s("words") == END_MARK {
            return None;
        }
        Some(json!({
            "kind": "topic",
            "id": t.i("id"),
            "name": t.s("words"),
            "text": ansi::render(&shown(t.s("text"))),
            "raw": t.raw(),
        }))
    }

    fn social(&self, id: i64) -> Option<Value> {
        let a = self.actions.row(*self.action_ix.get(&id)?);
        let texts: Vec<Value> = self
            .action_text(id)
            .into_iter()
            .filter(|(slot, text)| (0..11).contains(slot) && !text.is_empty())
            .map(|(slot, text)| {
                json!({"slot": slot, "who": SLOTS[usize::try_from(slot).unwrap_or(0)],
                       "text": ansi::render(&shown(text))})
            })
            .collect();
        Some(json!({
            "kind": "social",
            "id": format!("s{id}"),
            "name": a.s("name"),
            "targets": target_names(a.i("targets")),
            "texts": texts,
            "raw": a.raw(),
        }))
    }

    /// Search hits for the jump box: topics by their words, social actions by their name.
    pub fn help_hits(&self, q: &str, max: usize) -> Vec<Value> {
        let q = q.trim().to_lowercase();
        let topics = self
            .help_topics
            .iter()
            .filter(|t| t.s("words") != END_MARK && t.s("words").to_lowercase().contains(&q))
            .map(|t| {
                json!({"kind": "help", "hint": "help topic",
                       "link": {"t": "help", "id": t.i("id"), "name": t.s("words"), "missing": false}})
            });
        let socials = self
            .actions
            .iter()
            .filter(|a| a.s("name").to_lowercase().contains(&q))
            .map(|a| {
                json!({"kind": "help", "hint": "social action",
                       "link": {"t": "social", "id": format!("s{}", a.i("id")), "name": a.s("name"), "missing": false}})
            });
        topics.chain(socials).take(max).collect()
    }
}

fn match_name(rank: u8, needle: &str) -> &'static str {
    match (needle.is_empty(), rank) {
        (true, _) => "",
        (false, 0) => "topic",
        (false, _) => "text",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_match_before_text() {
        assert_eq!(rank("Rest Meditate", "Sit down.", "rest"), Some(0));
        assert_eq!(rank("Sleep", "You can rest here", "rest"), Some(1));
        assert_eq!(rank("Sleep", "Zzz", "rest"), None);
        assert_eq!(rank("Sleep", "Zzz", ""), Some(0));
    }

    #[test]
    fn stored_text_is_filled_in_and_lines_joined() {
        assert_eq!(shown("{talk_char}hi\r\n{{x}}"), ".hi\r{x}");
    }

    #[test]
    fn a_snippet_is_the_matching_line_without_colour() {
        assert_eq!(
            snippet("one\r\n\x1b[1;31mBig Rat\x1b[0m here\r\nthree", "rat"),
            "Big Rat here"
        );
    }

    #[test]
    fn target_bits_are_named() {
        assert_eq!(target_names(0x1 | 0x2 | 0x40), vec!["nobody", "a player"]);
    }
}
