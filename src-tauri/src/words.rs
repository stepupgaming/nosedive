//! Corrections: "open Chrome, actually no, Firefox".
//!
//! Asked for actions, Qwen4 hears actions: the words that were taken back are lost before it picks. So once something
//! has been done, the same sound is written down by a listener that knows nothing of actions, and the actions are picked
//! again from those words. The first answer stays unless the words hold a correction or plainly ask for something else.

use std::sync::LazyLock;

use regex::Regex;

use crate::actions::Wish;

const COMMON: &str = "Notepad, Paint, Calculator, Word, Excel, PowerPoint, Outlook, Teams, Chrome, Firefox, Edge, Spotify, Discord, Zoom, Slack, Steam";
const HEAR: &str = r#"You write down speech for a typist. Reply with exactly the words that were said, all of them, and nothing else. Never answer them, carry them out or tidy them up.
Keep the first word of a command ("type", "open", "search"), and keep the words people take back: "Type at two, sorry, at three." is written as "Type at two, sorry, at three."
Apps they may name: "#;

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

pub fn system(apps: &[String]) -> String {
  let mut names: Vec<&str> = apps
    .iter()
    .map(String::as_str)
    .filter(|n| n.split_whitespace().count() <= 3)
    .collect();
  names.extend(COMMON.split(", "));
  names.sort_unstable();
  names.dedup();
  format!("{HEAR}{}.", names.join(", "))
}

/// The listener writes "no, Thai food" as "No Thai food", which says the opposite.
pub fn mend(said: &str) -> String {
  let one_line = said.split_whitespace().collect::<Vec<_>>().join(" ");
  let said = EVER_MIND.replace_all(&one_line, "never mind");
  NO_WORD.replace_all(&said, "${1}no, $2").into_owned()
}

/// Can these be the words of that many seconds of speech?
pub fn believable(said: &str, seconds: f32) -> bool {
  !said.is_empty() && said.split_whitespace().count() as f32 <= 6.0 * seconds + 3.0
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

/// The actions to have instead of what was done, or `None` to leave them.
pub fn better(said: &str, picked: Vec<Wish>, done: &[Wish]) -> Option<Vec<Wish>> {
  let fix = corrects(said);
  if same(&picked, done, if fix { 1.0 } else { 0.6 })
    || (picked.is_empty() && !(fix && CANCEL.is_match(said)))
  {
    return None;
  }
  // Without a correction in the words, the first answer is right more often than this one. It only loses to an undo,
  // or to the same steps with a missed one added (a step said twice is a mishearing).
  let mut steps = picked.iter();
  let one = std::slice::from_ref::<Wish>;
  let repeats = picked
    .iter()
    .enumerate()
    .any(|(i, p)| picked[..i].iter().any(|q| same(one(p), one(q), 1.0)));
  let adds = !repeats
    && picked.len() > done.len()
    && done
      .iter()
      .all(|d| steps.any(|p| same(one(p), one(d), 0.6)));
  (fix || adds || picked.iter().any(|w| w.verb == "undo")).then_some(picked)
}

/// Do two answers come down to the same actions? `near`: how alike the words of a search or a text must be.
pub fn same(a: &[Wish], b: &[Wish], near: f64) -> bool {
  a.len() == b.len()
    && a
      .iter()
      .zip(b)
      .all(|(p, q)| p.verb == q.verb && alike(&p.verb, &p.arg, &q.arg, near))
}

fn alike(verb: &str, x: &str, y: &str, near: f64) -> bool {
  let words = |t: &str| {
    let t = t.to_lowercase();
    let mut w: Vec<String> = WORD.find_iter(&t).map(|m| m.as_str().to_owned()).collect();
    w.sort();
    w
  };
  let (x, y) = (words(x), words(y));
  if matches!(verb, "search" | "type" | "draw") {
    return x == y || ratio(&x.join(" "), &y.join(" ")) > near;
  }
  x.iter().all(|w| y.contains(w)) || y.iter().all(|w| x.contains(w))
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
  fn overrules_only_for_a_reason() {
    let w = |t: &str| crate::actions::parse(t);
    let kept = |said, picked, done| better(said, w(picked), &w(done)).is_none();
    assert!(kept(
      "Show the CARM window.",
      "show Holiday Photos",
      "show Halden CRM"
    ));
    assert!(kept(
      "Go to YouTube and open the calculator.",
      "web youtube.com\nsearch calculator",
      "web youtube.com\nopen calculator"
    ));
    assert!(kept(
      "Open Excel, then open Excel.",
      "open excel\nopen excel",
      "open excel"
    ));
    assert!(!kept("Open Word, no, Excel.", "open excel", "open word"));
    assert!(!kept(
      "Open the clock and search for the time.",
      "open clock\nsearch time",
      "search time"
    ));
    assert!(!kept("Scrap that last one.", "undo", "close that last one"));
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
