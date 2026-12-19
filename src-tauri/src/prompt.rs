//! What Qwen4 is told: the actions it may write, one per line, what is open and on screen, and what was done last.

pub const RULES: &str = r#"You control the user's computer by voice. Reply only with actions, one per line, in the order the user wants them:
open <app>
web <site address>
search <words>
type <text>
draw <what to draw>
close <window>
show <window>
click <name on screen>
scroll <up, down, top or bottom>
back
undo
none
Use "web" for a website, "search" to look something up, "type" to type or write down words the user dictates (even when they are about the user), "draw" for a picture, "close" to close a window that is open now, "show" to switch to a window that is open now, "click" to press something that is on screen now, "back" for the page before, "undo" when the user wants the last action taken back.
People change their mind while talking. After "no", "wait", "actually", "sorry" or "I mean", the new words replace the old ones: write only the final choice, never the one they dropped.
Anything else is: none. That covers sending, deleting and buying, questions to you, talk that isn't a command, and a command that stops before saying what it is about.
Examples:
"Open Word, um, no, Excel." -> open excel
"Go to Amazon, actually, eBay." -> web ebay.com
"Draw a tree, wait, no, a boat." -> draw a boat
"Type hi Tom, sorry, hi Tim." -> type hi Tim
"Open Excel and Word." -> open excel, then open word on the next line
"Type I am running late." -> type I am running late
"Order me a new keyboard." -> none
"Open the" -> none
"What a day, how was the party?" -> none
"Close it." when the last action was open excel -> close excel
"Close this." when the first open window is Report - Word -> close Report - Word"#;

pub const DRAW: &str = r#"You draw pictures as SVG for an 800 by 600 canvas that lies over the user's screen. Reply only with SVG elements, one per line, back to front. Allowed elements: rect, circle, ellipse, line, polygon. Give each a fill (and a stroke if it helps) as a hex colour. Leave the background empty: no rect behind the whole picture. No paths, gradients, groups, text or svg tag. Make it clear and colourful, with 8 to 25 elements."#;

/// What is on the screen when a command is spoken.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Scene {
  /// titles of the open windows, front first
  pub windows: Vec<String>,
  /// names of things in the front window that can be clicked
  pub names: Vec<String>,
  /// the last actions, oldest first
  pub recent: Vec<String>,
}

pub fn system(scene: &Scene) -> String {
  let list = |items: &[String], with: &str| {
    if items.is_empty() {
      "none".to_owned()
    } else {
      items.join(with)
    }
  };
  format!(
        "{RULES}\n\nOpen windows, front first: {}\nOn screen in the front window: {}\nLast actions, newest last: {}",
        list(&scene.windows, " | "),
        list(&scene.names, " | "),
        list(&scene.recent, "; "),
    )
}
