//! `theme.toml` as text that is edited in place: comments, order and unknown keys stay.

use lrs_theme::{Control, ElementKind, Property, Role, Template};
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, RawString, Table, TableLike, Value};

/// What a theme may say about itself.
pub const ABOUT: [&str; 4] = ["author", "description", "credits", "version"];
const ELEMENTS: &str = "element";
const MARK: char = '\u{feff}';
/// How far a copy is from its original.
const COPY_OFFSET: i64 = 10;

/// What `toml_edit` drops from a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Form {
    has_mark: bool,
    has_crlf: bool,
}

impl Form {
    /// The form of `text`, and the text without the byte order mark.
    pub fn split(text: &str) -> (Self, &str) {
        let unmarked = text.strip_prefix(MARK).unwrap_or(text);
        let first_line = text.split_once('\n').map(|(line, _)| line);
        let form = Self {
            has_mark: unmarked.len() < text.len(),
            has_crlf: first_line.is_some_and(|line| line.ends_with('\r')),
        };
        (form, unmarked)
    }

    /// `text` has the line ends of `toml_edit`.
    pub fn apply(self, mut text: String) -> String {
        if self.has_crlf {
            text = text.replace('\n', "\r\n");
        }
        if self.has_mark {
            text.insert(0, MARK);
        }
        text
    }
}

/// Methods that take an index panic if there is no such element.
#[derive(Clone)]
pub struct Document {
    toml: DocumentMut,
    kinds: &'static [ElementKind],
    form: Form,
}

impl Document {
    /// `text` must be a theme that loads with `kinds`.
    pub fn parse(text: &str, kinds: &'static [ElementKind]) -> Result<Self, String> {
        let (form, unmarked) = Form::split(text);
        let toml: DocumentMut = unmarked.parse().map_err(|error| format!("{error}"))?;
        let document = Self { toml, kinds, form };
        match (0..document.len()).find(|&index| document.known_kind(index).is_none()) {
            Some(index) => Err(format!("element {} has an unknown type", index + 1)),
            None => Ok(document),
        }
    }

    pub fn text(&self) -> String {
        self.form.apply(self.toml.to_string())
    }

    pub fn len(&self) -> usize {
        match self.toml.get(ELEMENTS) {
            Some(Item::ArrayOfTables(tables)) => tables.len(),
            Some(Item::Value(Value::Array(array))) => array.len(),
            _ => 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn kind(&self, index: usize) -> &'static ElementKind {
        self.known_kind(index).expect("checked by `parse`")
    }

    fn known_kind(&self, index: usize) -> Option<&'static ElementKind> {
        let key = self.element(index)?.get("type")?.as_str()?;
        self.kinds.iter().find(|kind| kind.key == key)
    }

    fn element(&self, index: usize) -> Option<&dyn TableLike> {
        match self.toml.get(ELEMENTS)? {
            Item::ArrayOfTables(tables) => tables.get(index).map(|table| table as _),
            Item::Value(Value::Array(array)) => {
                array.get(index)?.as_inline_table().map(|table| table as _)
            }
            _ => None,
        }
    }

    /// The property's value, or its default if the key is missing.
    pub fn get(&self, index: usize, property: &Property) -> Option<Value> {
        let written = self
            .element(index)
            .expect("the element exists")
            .get(property.key)
            .and_then(Item::as_value);
        written.map(plain).or_else(|| default(property))
    }

    /// A missing key stays missing if `value` is its default.
    pub fn set(&mut self, index: usize, key: &str, value: Value) {
        let property = property(self.kind(index), key);
        let current = self.get(index, property);
        if current.is_none_or(|current| !is_same(&current, &value)) {
            let element = self.tables().get_mut(index).expect("the element exists");
            put(element, key, value);
        }
    }

    /// A key above the elements.
    pub fn head(&self, key: &str) -> Option<Value> {
        self.toml.get(key)?.as_value().map(plain)
    }

    /// Without a text, a key of [`ABOUT`] goes away.
    pub fn set_head(&mut self, key: &str, value: Value) {
        if ABOUT.contains(&key) && value.as_str() == Some("") {
            self.toml.as_table_mut().remove(key);
            return;
        }
        if self.head(key).is_none_or(|old| !is_same(&old, &value)) {
            put(self.toml.as_table_mut(), key, value);
        }
    }

    /// Adds an element on top of the others. What is not `given` starts as the kind says.
    pub fn add(&mut self, kind: &'static ElementKind, given: Vec<(&'static str, Value)>) -> usize {
        let mut element = new_element(kind, given);
        element.decor_mut().set_prefix("\n");
        self.tables().push(element);
        self.len() - 1
    }

    /// Comments right above the element go with it.
    pub fn remove(&mut self, index: usize) {
        self.take(index);
    }

    /// The copy is right above the original.
    pub fn duplicate(&mut self, index: usize) -> usize {
        let place = self.kind(index).properties.iter();
        let place = place.clone().find(|property| property.role == Role::Move);
        let moved = place.and_then(|property| {
            let [x, y] = pair(&self.get(index, property)?)?;
            let at = [x, y].map(|v| v.saturating_add(COPY_OFFSET));
            Some((property.key, pair_value(at)))
        });
        let mut copy = self
            .tables()
            .get(index)
            .expect("the element exists")
            .clone();
        copy.decor_mut().set_prefix("\n");
        self.insert(index + 1, copy);
        if let Some((key, at)) = moved {
            self.set(index + 1, key, at);
        }
        index + 1
    }

    pub fn move_to(&mut self, from: usize, to: usize) {
        if from != to {
            let element = self.take(from);
            self.insert(to, element);
        }
    }

    /// The only sensor of an element: of its sensor property, or the one in its template.
    pub fn sensor(&self, index: usize) -> Option<String> {
        let properties = self.kind(index).properties;
        let text = |control: Control| {
            let property = properties.iter().find(|p| p.control == control)?;
            self.get(index, property)?.as_str().map(str::to_owned)
        };
        if let Some(id) = text(Control::Sensor) {
            return Some(id);
        }
        let template = Template::parse(&text(Control::Template)?).ok()?;
        let mut sensors = template.sensors();
        let first = sensors.next()?;
        sensors.all(|id| id == first).then(|| first.to_owned())
    }

    /// Keeps the sensor, the place and every property whose key and control both kinds have.
    pub fn turn_into(&mut self, index: usize, kind: &'static ElementKind) {
        let old = self.kind(index).properties;
        let sensor = self.sensor(index).and_then(|id| for_sensor(kind, &id));
        let mut given = Vec::new();
        for property in kind.properties {
            let same = |old: &&Property| match property.role {
                Role::Move => old.role == Role::Move,
                _ => old.key == property.key && old.control == property.control,
            };
            let value = match &sensor {
                Some((key, value)) if *key == property.key => Some(value.clone()),
                _ => old.iter().find(same).and_then(|old| self.get(index, old)),
            };
            given.extend(value.map(|value| (property.key, value)));
        }
        let mut element = new_element(kind, given);
        let old = self.tables().get_mut(index).expect("the element exists");
        *element.decor_mut() = old.decor().clone();
        element.set_position(old.position());
        *old = element;
    }

    /// The elements as `[[element]]`, which they are from now on.
    fn tables(&mut self) -> &mut ArrayOfTables {
        if !matches!(self.toml.get(ELEMENTS), Some(Item::ArrayOfTables(_))) {
            let inline = self.toml.remove_entry(ELEMENTS);
            let mut tables = ArrayOfTables::new();
            if let Some((key, Item::Value(Value::Array(array)))) = inline {
                let mut above = comments(key.leaf_decor().prefix());
                let below = comments(Some(array.trailing()));
                for value in array {
                    above += &comments(value.decor().prefix());
                    if let Value::InlineTable(table) = value {
                        let mut table = table.into_table();
                        table.decor_mut().set_prefix(format!("\n{above}"));
                        tables.push(table);
                    }
                    above.clear();
                }
                self.add_trailing(&below);
            }
            self.toml.insert(ELEMENTS, Item::ArrayOfTables(tables));
        }
        self.toml[ELEMENTS]
            .as_array_of_tables_mut()
            .expect("just made")
    }

    /// Removes the element with the comments right above it. Those above a blank line stay.
    fn take(&mut self, index: usize) -> Table {
        let mut element = self.tables().remove(index);
        let above = string(element.decor().prefix());
        let (staying, own) = above.split_at(own_comments(&above));
        element.decor_mut().set_prefix(own);
        if !staying.is_empty() {
            match self.tables().get_mut(index) {
                Some(next) => {
                    let below = string(next.decor().prefix());
                    next.decor_mut().set_prefix(format!("{staying}{below}"));
                }
                None => {
                    let below = string(Some(self.toml.trailing()));
                    self.toml.set_trailing(format!("{staying}{below}"));
                }
            }
        }
        element
    }

    fn insert(&mut self, index: usize, element: Table) {
        let tables = self.tables();
        tables.insert(index, element);
        // Tables are printed by their position in the file, and without one in their order here.
        for table in tables.iter_mut() {
            table.set_position(None);
        }
    }

    fn add_trailing(&mut self, comments: &str) {
        if !comments.is_empty() {
            let trailing = string(Some(self.toml.trailing()));
            self.toml.set_trailing(format!("\n{comments}{trailing}"));
        }
    }
}

/// The property of `kind` that shows the sensor `id`, and its value.
pub fn for_sensor(kind: &'static ElementKind, id: &str) -> Option<(&'static str, Value)> {
    let find = |control| kind.properties.iter().find(move |p| p.control == control);
    let sensor = find(Control::Sensor).map(|property| (property.key, id.into()));
    let template = || {
        let property = find(Control::Template)?;
        Some((property.key, format!("{{{id}}}").into()))
    };
    sensor.or_else(template)
}

pub fn default(property: &Property) -> Option<Value> {
    property.default.map(constant)
}

/// At most two decimals.
pub fn number_value(number: f64) -> Value {
    let rounded = (number * 100.0).round() / 100.0;
    if rounded.fract() == 0.0 {
        (rounded as i64).into()
    } else {
        rounded.into()
    }
}

pub fn pair_value(pair: [i64; 2]) -> Value {
    Value::Array(pair.into_iter().collect::<Array>())
}

pub fn pair(value: &Value) -> Option<[i64; 2]> {
    let array = value.as_array()?;
    let mut numbers = array.iter().map(Value::as_integer);
    match (numbers.next()?, numbers.next()?, numbers.next()) {
        (Some(x), Some(y), None) => Some([x, y]),
        _ => None,
    }
}

pub fn number(value: &Value) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|number| number as f64))
}

/// Whether both mean the same, however they are written.
pub fn is_same(a: &Value, b: &Value) -> bool {
    if let (Some(a), Some(b)) = (number(a), number(b)) {
        return a == b;
    }
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.value() == b.value(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| is_same(a, b))
        }
        _ => false,
    }
}

/// TOML that comes with a kind.
fn constant(toml: &str) -> Value {
    let value: Value = toml.parse().expect("a kind has valid TOML");
    plain(&value)
}

/// Without the spaces and comments around it.
fn plain(value: &Value) -> Value {
    let mut value = value.clone();
    value.decor_mut().clear();
    value
}

fn property(kind: &'static ElementKind, key: &str) -> &'static Property {
    let mut properties = kind.properties.iter();
    properties
        .find(|property| property.key == key)
        .unwrap_or_else(|| panic!("{} has no `{key}`", kind.key))
}

pub fn put(table: &mut Table, key: &str, value: Value) {
    let mut value = plain(&value);
    match table.get_mut(key).and_then(Item::as_value_mut) {
        Some(old) => {
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        None => {
            table.insert(key, Item::Value(value));
        }
    }
}

fn new_element(kind: &'static ElementKind, mut given: Vec<(&'static str, Value)>) -> Table {
    let mut element = Table::new();
    element.insert("type", toml_edit::value(kind.key));
    for property in kind.properties {
        let at = given.iter().position(|(key, _)| *key == property.key);
        let value = match at {
            Some(at) => Some(given.swap_remove(at).1),
            None => property.initial.map(constant),
        };
        if let Some(value) = value
            && default(property).is_none_or(|default| !is_same(&default, &value))
        {
            put(&mut element, property.key, value);
        }
    }
    element
}

fn string(raw: Option<&RawString>) -> String {
    raw.and_then(RawString::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// Only the comments, each in its own line.
fn comments(raw: Option<&RawString>) -> String {
    let raw = string(raw);
    let lines = raw.lines().map(str::trim);
    lines
        .filter(|line| line.starts_with('#'))
        .map(|line| format!("{line}\n"))
        .collect()
}

/// Where the last block of comments in the space above an element begins, with its blank lines.
fn own_comments(above: &str) -> usize {
    let mut own = 0;
    let mut end = 0;
    let mut has_comment = false;
    let mut was_blank = false;
    for line in above.split_inclusive('\n') {
        let is_blank = line.trim().is_empty();
        if is_blank && !was_blank && has_comment {
            own = end;
        }
        has_comment |= !is_blank;
        was_blank = is_blank;
        end += line.len();
    }
    own
}

#[cfg(test)]
mod tests {
    use lrs_theme::{Theme, element_kinds, system_fonts};

    use super::*;
    use crate::tests::{kind, theme_text};

    const TEXT: &str = r##"# My theme
name = "Mine"   # short
size = [320, 480]
background = "#101010"

# The title
[[element]]
type = "text"
text = "Hello"  # greeting
at = [ 20,40 ]
font = "segoeuib.ttf"
font_size = 26
color = "#ffffff"

# Meters

# CPU
[[element]]
type = "bar"
sensor = "cpu/load/total"
at = [20, 60]
size = [200, 18]
color = "#46a0ff"

[[element]]
type = "rectangle"
at = [1, 2]
size = [3, 4]
color = "#020202"
# The end
"##;

    fn parse(text: &str) -> Document {
        Document::parse(text, element_kinds()).unwrap()
    }

    fn loads(document: &Document) {
        let folder = std::path::Path::new(".");
        Theme::parse(&document.text(), folder, &system_fonts()).unwrap();
    }

    /// `TEXT` after `edit` must differ from it only by `changes`, however its lines end.
    fn check(edit: impl Fn(&mut Document), changes: &[(&str, &str)]) {
        let mut expected = TEXT.to_owned();
        for (from, to) in changes {
            assert_eq!(expected.matches(from).count(), 1, "{from:?}");
            expected = expected.replace(from, to);
        }
        for (mark, line_end) in [("", "\n"), ("\u{feff}", "\r\n")] {
            let dress = |text: &str| format!("{mark}{}", text.replace('\n', line_end));
            let mut document = parse(&dress(TEXT));
            assert_eq!(document.text(), dress(TEXT));
            edit(&mut document);
            assert_eq!(document.text(), dress(&expected));
            loads(&document);
        }
    }

    #[test]
    fn editing_keeps_everything_else() {
        check(
            |document| document.set(0, "text", "Hi \"you\"".into()),
            &[(r#""Hello""#, r#"'Hi "you"'"#)],
        );
        check(
            |document| document.set(0, "at", pair_value([-5, 7])),
            &[("[ 20,40 ]", "[-5, 7]")],
        );
        check(
            |document| document.set(0, "rotation", number_value(30.0)),
            &[("\"#ffffff\"\n", "\"#ffffff\"\nrotation = 30\n")],
        );
        check(
            |document| document.set(2, "radius", number_value(4.0)),
            &[("\"#020202\"\n", "\"#020202\"\nradius = 4\n")],
        );
        check(
            |document| document.set_head("name", "Yours".into()),
            &[("\"Mine\"", "\"Yours\"")],
        );
        check(
            |document| document.remove(0),
            &[(
                &TEXT[TEXT.find("\n# The title").unwrap()..TEXT.find("\n# Meters").unwrap()],
                "",
            )],
        );
        // A comment over a blank line belongs to what follows, not to the element.
        check(
            |document| document.remove(1),
            &[(
                &TEXT[TEXT.find("\n# CPU").unwrap()
                    ..TEXT.find("\n[[element]]\ntype = \"rect").unwrap()],
                "",
            )],
        );
        check(
            |document| assert_eq!(document.duplicate(2), 3),
            &[(
                "\"#020202\"\n",
                "\"#020202\"\n\n[[element]]\ntype = \"rectangle\"\nat = [11, 12]\nsize = [3, 4]\n\
                 color = \"#020202\"\n",
            )],
        );
        check(
            |document| {
                let kinds = element_kinds();
                assert_eq!(document.add(kind(kinds, "triangle"), Vec::new()), 3);
                document.remove(3);
            },
            &[],
        );
    }

    #[test]
    fn a_file_without_a_last_line_end_loads() {
        let mut document = parse(TEXT.trim_end());
        document.set(0, "font_size", number_value(27.5));
        assert!(document.text().contains("font_size = 27.5\n"));
        loads(&document);
    }

    #[test]
    fn moving_an_element_takes_its_comment_along() {
        let title = &TEXT[TEXT.find("\n# The title").unwrap()..TEXT.find("\n# Meters").unwrap()];
        let end = "# The end\n";
        let without = TEXT.replace(title, "");
        let expected = without.replace(end, &format!("{title}{end}"));
        let mut document = parse(TEXT);
        document.move_to(0, 2);
        assert_eq!(document.text(), expected);
        document.move_to(2, 0);
        // The heading stays above everything that follows it.
        assert_eq!(document.kind(0).key, "text");
        assert!(
            document
                .text()
                .contains("# The title\n[[element]]\ntype = \"text\"")
        );
        assert!(
            document
                .text()
                .contains("# CPU\n[[element]]\ntype = \"bar\"")
        );
        loads(&document);
    }

    #[test]
    fn inline_elements_can_be_edited() {
        let text = r##"name = "a"
size = [320, 480]
# Everything
element = [
    { type = "rectangle", at = [1, 2], size = [3, 4], color = "#010101" },
    # Second
    { type = "ellipse", at = [5, 6], size = [7, 8], color = "#020202" },
]
background = "#000000"
"##;
        let mut document = parse(text);
        assert_eq!(document.text(), text);
        assert_eq!((document.len(), document.kind(1).key), (2, "ellipse"));
        document.set(1, "at", pair_value([9, 9]));
        let expected = r##"name = "a"
size = [320, 480]
background = "#000000"

# Everything
[[element]]
type = "rectangle"
at = [1, 2]
size = [3, 4]
color = "#010101"

# Second
[[element]]
type = "ellipse"
at = [9, 9]
size = [7, 8]
color = "#020202"
"##;
        assert_eq!(document.text(), expected);
        loads(&document);
    }

    #[test]
    fn a_missing_key_equal_to_its_default_stays_missing() {
        let mut document = parse(TEXT);
        document.set(0, "align", "left".into());
        document.set(0, "rotation", 0.0.into());
        // The same number, written differently.
        document.set(0, "font_size", 26.0.into());
        assert_eq!(document.text(), TEXT);
        document.set(0, "align", "right".into());
        document.set(0, "align", "left".into());
        assert!(document.text().contains("align = \"left\""));
    }

    #[test]
    fn every_kind_can_be_added() {
        for kind in element_kinds() {
            let must_choose = |p: &&Property| p.default.is_none() && p.initial.is_none();
            let mut document = parse(&theme_text(""));
            let choices: Vec<_> = kind.properties.iter().filter(must_choose).collect();
            let sensor = choices.iter().find(|p| p.control == Control::Sensor);
            let given = sensor.map(|property| (property.key, "cpu/load/total".into()));
            if choices.len() > given.iter().len() {
                continue;
            }
            assert_eq!(document.add(kind, given.into_iter().collect()), 0);
            loads(&document);
            for property in kind.properties {
                let value = document.get(0, property).unwrap();
                document.set(0, property.key, value);
            }
            loads(&document);
        }
    }

    #[test]
    fn the_only_sensor_is_found() {
        let text = |text: &str| {
            let mut document = parse(TEXT);
            document.set(0, "text", text.into());
            document.sensor(0)
        };
        assert_eq!(text("CPU"), None);
        assert_eq!(text("{cpu/load/total|1} %"), Some("cpu/load/total".into()));
        assert_eq!(text("{a/b}{a/b|0}"), Some("a/b".into()));
        assert_eq!(text("{a/b}{a/c}"), None);
        assert_eq!(parse(TEXT).sensor(1), Some("cpu/load/total".into()));
        assert_eq!(parse(TEXT).sensor(2), None);
    }

    #[test]
    fn turning_into_another_kind_and_back_keeps_the_sensor() {
        let kinds = element_kinds();
        let mut document = parse(TEXT);
        document.set(1, "rotation", 30.into());
        document.set(1, "color", "#123456".into());
        document.turn_into(1, kind(kinds, "text"));
        loads(&document);
        let get = |document: &Document, key| {
            let property = property(document.kind(1), key);
            document.get(1, property).unwrap().to_string()
        };
        assert_eq!(get(&document, "text"), r#""{cpu/load/total}""#);
        assert_eq!(get(&document, "at"), "[20, 60]");
        assert_eq!(get(&document, "rotation"), "30");
        assert_eq!(get(&document, "color"), r##""#123456""##);
        assert!(
            document
                .text()
                .contains("# CPU\n[[element]]\ntype = \"text\"")
        );
        document.turn_into(1, kind(kinds, "bar"));
        loads(&document);
        assert_eq!(get(&document, "sensor"), r#""cpu/load/total""#);
        assert_eq!(get(&document, "color"), r##""#123456""##);
    }

    #[test]
    fn numbers_have_at_most_two_decimals() {
        let text = |number| number_value(number).to_string();
        assert_eq!(text(26.0), "26");
        assert_eq!(text(-0.001), "0");
        assert_eq!(text(12.345), "12.35");
        assert_eq!(text(0.1_f32.into()), "0.1");
    }
}
