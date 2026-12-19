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

/// How a name sounds, roughly: letters that are easily confused by ear become one, and vowels after the first go.
fn sound(name: &str) -> String {
  let mut t = name.to_lowercase();
  for (from, to) in [
    ("ph", "f"),
    ("th", "t"),
    ("ck", "k"),
    ("wh", "w"),
    ("kn", "n"),
    ("qu", "k"),
    ("x", "ks"),
  ] {
    t = t.replace(from, to);
  }
  let mut out = String::new();
  for c in t.chars() {
    let c = match c {
      'a' | 'e' | 'i' | 'o' | 'u' | 'y' => 'a',
      'b' | 'p' => 'p',
      'd' | 't' => 't',
      'c' | 'g' | 'k' | 'q' => 'k',
      's' | 'z' | 'j' => 's',
      'v' | 'f' => 'f',
      'm' | 'n' => 'n',
      'h' | 'w' => continue,
      c if c.is_alphanumeric() => c,
      _ => continue,
    };
    if !out.ends_with(c) && (c != 'a' || out.is_empty()) {
      out.push(c);
    }
  }
  out
}

/// How near a misheard name must be to one that is on the screen now.
pub const ON_SCREEN: f64 = 0.68;

/// The name that was probably meant by one that is nowhere: "Martha" when only "Maria" is on screen. It has to sound alike,
/// begin the same, and be clearly nearer than any other name; two that are about as near give nothing. `least` is how near,
/// 0 to 1: lower when the name is sure to be in the list.
pub fn near<'a>(said: &str, names: impl IntoIterator<Item = &'a str>, least: f64) -> Option<usize> {
  let split = |t: &str| -> Vec<String> {
    let t = t.to_lowercase();
    WORD.find_iter(&t).map(|m| m.as_str().to_owned()).collect()
  };
  let q = split(said);
  let whole = q.concat();
  if whole.len() < 4 {
    return None;
  }
  let alike = |part: &[String]| {
    let n = part.concat();
    let (a, b) = (sound(&whole), sound(&n));
    let same_start = a.chars().next() == b.chars().next();
    // numbers are never near one another: "invoice 12" isn't "invoice 13"
    let digits = |t: &str| t.chars().filter(char::is_ascii_digit).collect::<String>();
    if !same_start || n.len() < 3 || digits(&whole) != digits(&n) {
      return 0.0;
    }
    f64::midpoint(ratio(&whole, &n), ratio(&a, &b))
  };
  // the whole name, or as many words of it as were said, one more or one less
  let best = |name: &str| {
    let words = split(name);
    let sizes = [q.len() - 1, q.len(), q.len() + 1];
    let parts = sizes
      .into_iter()
      .filter(|n| *n > 0)
      .flat_map(|n| words.windows(n));
    parts.map(alike).fold(alike(&words), f64::max)
  };
  let mut scores: Vec<(f64, usize, String)> = names
    .into_iter()
    .enumerate()
    .map(|(i, n)| (best(n), i, n.to_lowercase()))
    .collect();
  scores.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
  let first = scores.first()?;
  let next = scores.iter().find(|s| s.2 != first.2).map_or(0.0, |s| s.0);
  (first.0 >= least && first.0 - next >= 0.1).then_some(first.1)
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
  fn finds_the_name_that_was_meant() {
    let pick =
      |said, names: &[&'static str]| near(said, names.iter().copied(), ON_SCREEN).map(|i| names[i]);
    let people = ["Maria", "Inbox", "Send", "Thomas Weber", "Calendar"];
    assert_eq!(pick("Martha", &people), Some("Maria"));
    assert_eq!(pick("Tomas Webber", &people), Some("Thomas Weber"));
    assert_eq!(
      pick("Cubby base", &["KubeBase", "Notepad"]),
      Some("KubeBase")
    );
    assert_eq!(pick("Settings", &people), None);
    assert_eq!(pick("Print", &["Paint", "Point"]), None); // either could be meant
    assert_eq!(pick("invoice 12", &["Invoice 13"]), None);
    assert_eq!(pick("Play", &["Display", "Pause"]), None);
  }

  #[test]
  fn ratio_is_difflibs() {
    assert!((ratio("notepad", "note pad") - 14.0 / 15.0).abs() < 1e-9);
    assert!((ratio("abcd", "bcde") - 0.75).abs() < 1e-9);
  }
}
