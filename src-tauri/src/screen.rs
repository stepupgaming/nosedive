//! What is in the front window, through Windows' accessibility: things to click, and the text box in use.

use uiautomation::controls::ControlType;
use uiautomation::patterns::*;
use uiautomation::types::{
  ElementMode, Point, PropertyConditionFlags, TextPatternRangeEndpoint, TextUnit, TreeScope,
  UIProperty,
};
use uiautomation::variants::Variant;
use uiautomation::{Result, UIAutomation, UIElement};

use crate::win::{self, squash, Id};
use crate::words::{near, ratio, ON_SCREEN};

const CLICKABLE: [ControlType; 13] = [
  ControlType::Button,
  ControlType::Hyperlink,
  ControlType::MenuItem,
  ControlType::TabItem,
  ControlType::ListItem,
  ControlType::CheckBox,
  ControlType::RadioButton,
  ControlType::ComboBox,
  ControlType::Edit,
  ControlType::TreeItem,
  ControlType::SplitButton,
  ControlType::DataItem,
  ControlType::Image,
];
const MOST: usize = 60;

/// One per thread.
pub struct Screen(UIAutomation);

pub struct TextBox {
  element: UIElement,
  pub id: Vec<i32>,
}

impl Screen {
  pub fn new() -> Result<Self> {
    UIAutomation::new().map(Self)
  }

  /// Things in a window that can be clicked and are on screen now, with their names, in reading order.
  pub fn clickable(&self, w: Id) -> Result<Vec<(String, UIElement)>> {
    let mut root = self.0.element_from_handle(w.into())?;
    if win::is_browser(w) {
      // the page, without the browser's own buttons
      let page = self.is(ControlType::Document)?;
      if let Ok(page) = root.find_first(TreeScope::Descendants, &page) {
        root = page;
      }
    }
    let mut any = self.is(CLICKABLE[0])?;
    for kind in &CLICKABLE[1..] {
      any = self.0.create_or_condition(any, self.is(*kind)?)?;
    }
    let here =
      self
        .0
        .create_property_condition(UIProperty::IsOffscreen, Variant::from(false), None)?;
    let wanted = self.0.create_and_condition(any, here)?;
    let cache = self.0.create_cache_request()?;
    cache.add_property(UIProperty::Name)?;
    cache.set_element_mode(ElementMode::Full)?;
    let mut out: Vec<(String, UIElement)> = Vec::new();
    for e in root.find_all_build_cache(TreeScope::Descendants, &wanted, &cache)? {
      let name = tidy(&e.get_cached_name().unwrap_or_default());
      let fits = (1..=40).contains(&name.chars().count()) && !squash(&name).is_empty();
      if fits && out.iter().all(|(n, _)| !n.eq_ignore_ascii_case(&name)) {
        out.push((name, e));
        if out.len() == MOST {
          break;
        }
      }
    }
    Ok(out)
  }

  /// The thing with exactly this name, which is quicker to find than all of them.
  pub fn named(&self, w: Id, name: &str) -> Option<UIElement> {
    let root = self.0.element_from_handle(w.into()).ok()?;
    let any_case = Some(PropertyConditionFlags::IgnoreCase);
    let named = self
      .0
      .create_property_condition(UIProperty::Name, Variant::from(name), any_case)
      .ok()?;
    let here = self
      .0
      .create_property_condition(UIProperty::IsOffscreen, Variant::from(false), None)
      .ok()?;
    let mut any = self.is(CLICKABLE[0]).ok()?;
    for kind in &CLICKABLE[1..] {
      any = self.0.create_or_condition(any, self.is(*kind).ok()?).ok()?;
    }
    let wanted = self.0.create_and_condition(named, here).ok()?;
    let wanted = self.0.create_and_condition(wanted, any).ok()?;
    root.find_first(TreeScope::Descendants, &wanted).ok()
  }

  /// The thing at a place on the desktop, if it can be clicked and has a name.
  pub fn at(&self, x: i32, y: i32) -> Option<(String, UIElement)> {
    let walker = self.0.get_control_view_walker().ok()?;
    let mut e = self.0.element_from_point(Point::new(x, y)).ok()?;
    let mut inner = String::new(); // the words on a button can belong to a text inside it
    for _ in 0..6 {
      let name = tidy(&e.get_name().unwrap_or_default());
      if CLICKABLE.contains(&e.get_control_type().ok()?) {
        let name = format!("{name} {inner}").trim().to_owned();
        return (!name.is_empty()).then_some((name, e));
      }
      if inner.is_empty() && name.chars().count() <= 80 {
        inner = name;
      }
      e = walker.get_parent(&e).ok()?;
    }
    None
  }

  fn is(&self, kind: ControlType) -> Result<uiautomation::core::UICondition> {
    self
      .0
      .create_property_condition(UIProperty::ControlType, Variant::from(kind as i32), None)
  }

  /// The text box that has the keyboard, if what has it is one that may be typed in.
  pub fn text_box(&self) -> Option<TextBox> {
    let e = self.0.get_focused_element().ok()?;
    let kind = e.get_control_type().ok()?;
    if !matches!(
      kind,
      ControlType::Edit | ControlType::Document | ControlType::ComboBox
    ) || e.is_password().unwrap_or(true)
    {
      return None;
    }
    // a web page is also a "document", but a read-only one. A search box with suggestions is a "combo box"
    let writable = match e.get_pattern::<UIValuePattern>() {
      Ok(v) => !v.is_readonly().unwrap_or(true),
      Err(_) => kind == ControlType::Edit,
    };
    let id = e.get_runtime_id().ok()?;
    (writable || win::exe(win::front()) == "notepad.exe").then_some(TextBox { element: e, id })
  }

  /// How many pages a browser window has.
  pub fn tabs(&self, w: Id) -> Option<usize> {
    fn count(walker: &uiautomation::core::UITreeWalker, e: &UIElement, depth: u8) -> usize {
      let mut n = 0;
      let mut child = walker.get_first_child(e).ok();
      while let Some(c) = child {
        match c.get_control_type() {
          Ok(ControlType::TabItem) => n += 1,
          Ok(ControlType::Document) | Err(_) => {}
          Ok(_) if depth < 12 => n += count(walker, &c, depth + 1),
          Ok(_) => {}
        }
        child = walker.get_next_sibling(&c).ok();
      }
      n
    }
    let root = self.0.element_from_handle(w.into()).ok()?;
    let walker = self.0.get_control_view_walker().ok()?;
    Some(count(&walker, &root, 0)).filter(|n| *n > 0)
  }
}

impl TextBox {
  pub fn is_empty(&self) -> Option<bool> {
    let range = self
      .element
      .get_pattern::<UITextPattern>()
      .ok()?
      .get_document_range()
      .ok()?;
    Some(range.get_text(1).ok()?.is_empty())
  }

  /// The `n` characters just before the caret, or `None` if the box can't say or something is selected.
  pub fn before_caret(&self, n: usize) -> Option<String> {
    if let Ok(p) = self.element.get_pattern::<UITextPattern>() {
      let range = p.get_selection().ok()?.into_iter().next()?;
      if !range.get_text(1).ok()?.is_empty() {
        return None;
      }
      range
        .move_endpoint_by_unit(
          TextPatternRangeEndpoint::Start,
          TextUnit::Character,
          -(n as i32),
        )
        .ok()?;
      return range.get_text(-1).ok();
    }
    // a classic Windows text box: ask it where its caret is
    let text = self
      .element
      .get_pattern::<UIValuePattern>()
      .ok()?
      .get_value()
      .ok()?;
    let edit: Id = self.element.get_native_window_handle().ok()?.into();
    let (a, b) = if edit == 0 {
      return None;
    } else {
      win::selection(edit)
    };
    let units: Vec<u16> = text.encode_utf16().collect();
    (a == b && b > 0 && b <= units.len())
      .then(|| String::from_utf16_lossy(&units[b.saturating_sub(n)..b]))
  }
}

/// Press it, choose it, or put the keyboard in it: whatever a click on it would do.
pub fn click(e: &UIElement) -> Result<()> {
  if matches!(e.get_control_type(), Ok(ControlType::Edit)) {
    return e.set_focus();
  }
  if let Ok(p) = e.get_pattern::<UIInvokePattern>() {
    return p.invoke();
  }
  if let Ok(p) = e.get_pattern::<UISelectionItemPattern>() {
    return p.select();
  }
  if let Ok(p) = e.get_pattern::<UITogglePattern>() {
    return p.toggle();
  }
  if let Ok(p) = e.get_pattern::<UIExpandCollapsePattern>() {
    return p.expand();
  }
  e.click()
}

/// The thing meant by a name: the first of the best matches.
pub fn find<T>(name: &str, mut things: Vec<(String, T)>) -> Option<(String, T)> {
  let q = squash(name);
  if q.is_empty() {
    return None;
  }
  let score = |n: &str| {
    let n = squash(n);
    if n == q {
      4
    } else if q.len() > 2 && (n.starts_with(&q) || (n.len() > 3 && q.starts_with(&n))) {
      3
    } else if q.len() > 3 && n.contains(&q) {
      2
    } else {
      u8::from(ratio(&q, &n) >= 0.8)
    }
  };
  // of equals the first
  let best = (0..things.len())
    .rev()
    .max_by_key(|&i| score(&things[i].0))?;
  let found = if score(&things[best].0) > 0 {
    best
  } else {
    near(name, things.iter().map(|t| t.0.as_str()), ON_SCREEN)? // misheard
  };
  Some(things.swap_remove(found))
}

/// One line, without the sign that separates names in the model's list.
fn tidy(name: &str) -> String {
  name
    .replace('|', " ")
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
}
