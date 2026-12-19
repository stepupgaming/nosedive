//! Corrections: "open Chrome, actually no, Firefox".
//!
//! Asked for actions, Qwen4 hears actions: the words that were taken back are lost before it picks. So it writes the
//! words first. If those hold a correction, the actions are picked again from the words alone.

use std::sync::LazyLock;

use regex::Regex;

use crate::actions::Wish;

macro_rules! re {
  ($name:ident, $text:expr) => {
    static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).expect("a valid pattern"));
  };
}
re!(
  CUE,
  r"(?i)\b(no|wait|actually|sorry|i mean|i meant|scratch that|make (?:that|it)|instead|rather|never ?mind|ever mind|forget (?:it|that)|cancel(?: that)?|oops|not that)\b"
);
re!(
  CANCEL,
  r"(?i)\b(never ?mind|ever mind|forget (?:it|that)|scratch that|cancel|don'?t)\b"
);
re!(
  DROPPED,
  r"(?i)\b(?:never ?mind|forget (?:it|that|about it)|scratch that|cancel(?: that)?)\W*$"
);
// the word right after "type" or "search for" starts what is typed or looked up: "type no, I can't come"
re!(
  START,
  r"(?i)^\W*(?:(?:please|ok(?:ay)?|and|then|um+|uh+|can you|could you)\W+)*(?:type|write(?: down)?|take|tape|tight|search(?: for)?|look up|google)\W+(?:no|sorry|actually|wait)\b"
);
re!(QUOTED, r#"(?i)["“](?:no|sorry|actually|wait)\b[^"”]*["”]"#); // a title that starts with "No"
re!(EVER_MIND, r"\bI'll ever mind\b"); // how it hears "... never mind"
re!(NO_WORD, r#"(?i)([.?!,]["”']?\s+)no\s+(\w)"#);
re!(WORD, r"[a-z0-9]+");

/// The listener writes "no, Thai food" as "No Thai food", which says the opposite.
pub fn mend(said: &str) -> String {
  let one_line = said.split_whitespace().collect::<Vec<_>>().join(" ");
  let said = EVER_MIND.replace_all(&one_line, "never mind");
  NO_WORD.replace_all(&said, "${1}no, $2").into_owned()
}

pub fn corrects(said: &str) -> bool {
  let rest = START.replace(said, "");
  let cut = rest.len() < said.len();
  let rest = QUOTED.replace_all(&rest, "");
  CUE.find(&rest).is_some_and(|m| cut || m.start() > 3)
}

/// The command was taken back as a whole: "open Word ... actually, forget it".
pub fn dropped(said: &str) -> bool {
  corrects(said) && DROPPED.is_match(said)
}

/// Was something called off, so that doing nothing can be the right answer?
pub fn cancels(said: &str) -> bool {
  CANCEL.is_match(said)
}

/// "Open the green ones": no name on the screen says green, so a click on one is a guess. Look at the screen for it.
pub fn look_instead(said: &str, mut wishes: Vec<Wish>) -> Vec<Wish> {
  let words = |t: &str| -> Vec<String> {
    let t = t.to_lowercase();
    let all = WORD.find_iter(&t).map(|m| m.as_str().to_owned());
    all.filter(|w| w.len() > 2 && w != "the").collect()
  };
  let heard = words(said);
  let guess = |w: &Wish| {
    let name = words(&w.arg);
    w.verb == "click"
      && !name.is_empty()
      && !name
        .iter()
        .any(|n| heard.iter().any(|h| ratio(n, h) >= 0.75))
  };
  if let Some(i) = wishes.iter().position(guess) {
    wishes.retain(|w| w.verb != "click");
    if let Some(look) = Wish::new("look", said) {
      wishes.insert(i.min(wishes.len()), look);
    }
  }
  wishes
}

/// Do two actions come down to the same thing?
pub fn same(a: &Wish, b: &Wish) -> bool {
  let words = |t: &str| {
    let t = t.to_lowercase();
    let mut w: Vec<String> = WORD.find_iter(&t).map(|m| m.as_str().to_owned()).collect();
    w.sort();
    w
  };
  let (x, y) = (words(&a.arg), words(&b.arg));
  a.verb == b.verb
    && (x == y
      || !matches!(a.verb, "search" | "type" | "draw" | "look" | "say")
        && (x.iter().all(|w| y.contains(w)) || y.iter().all(|w| x.contains(w))))
}

/// How alike two strings are, 0 to 1: twice the characters in matching blocks over all of them (Ratcliff and Obershelp).
pub fn ratio(a: &str, b: &str) -> f64 {
  fn matching(a: &[char], b: &[char]) -> usize {
    let (mut best, mut at) = (0, (0, 0));
    let mut row = vec![0usize; b.len() + 1];
    for (i, x) in a.iter().enumerate() {
      for j in (0..b.len()).rev() {
        row[j + 1] = if *x == b[j] { row[j] + 1 } else { 0 };
        if row[j + 1] > best {
          best = row[j + 1];
          at = (i + 1 - best, j + 1 - best);
        }
      }
    }
    if best == 0 {
      return 0;
    }
    best + matching(&a[..at.0], &b[..at.1]) + matching(&a[at.0 + best..], &b[at.1 + best..])
  }
  let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
  if a.is_empty() && b.is_empty() {
    return 1.0;
  }
  2.0 * matching(&a, &b) as f64 / (a.len() + b.len()) as f64
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn looks_when_no_name_was_said() {
    let after = |said, answer| {
      let w = look_instead(said, crate::actions::parse(answer));
      w.iter().map(Wish::short).collect::<Vec<_>>()
    };
    let green = "Nice, open the green ones.";
    let guess = "click Headphones\nclick Speakers\nclick Help";
    assert_eq!(after(green, guess), [format!("look {green}")]);
    assert_eq!(
      after("Add it to the cart.", "click Add to bag"),
      ["click Add to bag"]
    );
    assert_eq!(
      after("Go to speakers.", "click Speakers"),
      ["click Speakers"]
    );
  }

  #[test]
  fn finds_corrections() {
    assert!(corrects("Open Chrome, actually no, Firefox."));
    assert!(corrects("Type at two, sorry, at three."));
    assert!(!corrects("Type no, I can't come."));
    assert!(!corrects("No Country for Old Men"));
    assert!(!corrects("Open the calculator."));
    assert!(dropped("Open Word, actually, forget it."));
  }

  #[test]
  fn mends_a_swallowed_comma() {
    assert_eq!(
      mend("Search for pizza. No Thai food."),
      "Search for pizza. no, Thai food."
    );
  }

  #[test]
  fn ratio_is_difflibs() {
    assert!((ratio("notepad", "note pad") - 14.0 / 15.0).abs() < 1e-9);
    assert!((ratio("abcd", "bcde") - 0.75).abs() < 1e-9);
  }
}
