//! Reads a flow: its steps, what leads from one to the next, and the groups they are in. Its colours are left to the
//! theme of the window.

use super::{
    Why, label,
    nodes::{Along, Edge, End, Flow, Form, Group, Head, Ink, Node},
};

/// More than this is nothing a person reads in a conversation.
const MOST: (usize, usize) = (200, 400);
/// The same of groups, and of those in one another.
const GROUPS: (usize, usize) = (60, 12);
/// The longest of what is said between two `;`, in bytes.
const LONGEST: usize = 5_000;
/// What only says how it looks or what a press does.
const LOOKS: [&str; 9] =
    ["classDef", "class", "style", "linkStyle", "click", "direction", "accTitle", "accDescr", "title"];

/// How each form is written.
const FORMS: [(&str, &str, Form); 16] = [
    ("(((", ")))", Form::Ring),
    ("([", "])", Form::Stadium),
    ("((", "))", Form::Circle),
    ("[[", "]]", Form::Routine),
    ("[(", ")]", Form::Drum),
    ("[/", "/]", Form::Lean(true)),
    ("[/", "\\]", Form::Trapeze(true)),
    ("[\\", "\\]", Form::Lean(false)),
    ("[\\", "/]", Form::Trapeze(false)),
    ("{{", "}}", Form::Hexagon),
    ("{", "}", Form::Diamond),
    ("(", ")", Form::Round),
    ("[", "]", Form::Box),
    (">", "]", Form::Flag),
    ("(-", "-)", Form::Stadium),
    ("[|", "|]", Form::Box),
];

/// The names of the forms where one is asked by its name.
const NAMED: [(&str, Form); 22] = [
    ("rect", Form::Box),
    ("proc", Form::Box),
    ("rounded", Form::Round),
    ("event", Form::Round),
    ("stadium", Form::Stadium),
    ("terminal", Form::Stadium),
    ("pill", Form::Stadium),
    ("fr-rect", Form::Routine),
    ("subproc", Form::Routine),
    ("cyl", Form::Drum),
    ("db", Form::Drum),
    ("database", Form::Drum),
    ("circle", Form::Circle),
    ("circ", Form::Circle),
    ("dbl-circ", Form::Ring),
    ("diam", Form::Diamond),
    ("decision", Form::Diamond),
    ("hex", Form::Hexagon),
    ("lean-r", Form::Lean(true)),
    ("lean-l", Form::Lean(false)),
    ("odd", Form::Flag),
    ("text", Form::Bare),
];

pub fn read(lines: &[(usize, &str)]) -> Result<Flow, Why> {
    let mut flow = Flow::default();
    let mut open = Vec::new();
    let head = lines.first().map_or("", |(_, line)| line);
    let head = head.split_once([' ', '\t', ';']).map_or("", |(_, rest)| rest).trim();
    let along = head.split([' ', '\t', ';']).next().unwrap_or_default();
    let rest = match Along::of(along) {
        Some(known) => {
            flow.along = known;
            &head[along.len()..]
        }
        None => head,
    };
    let first = lines.first().map(|(number, _)| (*number, rest));
    for (number, line) in first.into_iter().chain(lines[1.min(lines.len())..].iter().copied()) {
        for said in parts(line) {
            line_of(&mut flow, &mut open, said, Why::Line(number))?;
            if flow.nodes.len() > MOST.0 || flow.groups.len() > GROUPS.0 || open.len() > GROUPS.1 {
                return Err(Why::Large);
            }
        }
    }
    // A name that is both is the group: the step was only a mention of it.
    let ends = |end: &mut End, flow: &Flow| {
        if let End::Node(node) = *end
            && let Some(group) = flow.groups.iter().position(|group| group.id == flow.nodes[node].id)
        {
            *end = End::Group(group);
        }
    };
    let mut edges = std::mem::take(&mut flow.edges);
    for edge in &mut edges {
        ends(&mut edge.from, &flow);
        ends(&mut edge.to, &flow);
    }
    flow.edges = edges;
    if flow.nodes.is_empty() { Err(Why::Line(lines.first().map_or(1, |(number, _)| *number))) } else { Ok(flow) }
}

/// What a line says one after the other: a `;` parts it where it is in no label.
fn parts(line: &str) -> impl Iterator<Item = &str> {
    let (mut quoted, mut depth, mut barred) = (false, 0_i32, false);
    let cut = line.split(move |sign: char| {
        match sign {
            '"' => quoted = !quoted,
            '[' | '(' | '{' if !quoted => depth += 1,
            ']' | ')' | '}' if !quoted => depth -= 1,
            '|' if !quoted && depth == 0 => barred = !barred,
            _ => {}
        }
        sign == ';' && !quoted && depth <= 0 && !barred
    });
    cut.map(str::trim).filter(|part| !part.is_empty())
}

/// Reads what a line says, or fails as `bad` when nobody could.
fn line_of(flow: &mut Flow, open: &mut Vec<usize>, line: &str, bad: Why) -> Result<(), Why> {
    if line.len() > LONGEST {
        return Err(Why::Large);
    }
    let word = line.split([' ', '\t', ':']).next().unwrap_or_default();
    if line == "end" {
        return open.pop().map(drop).ok_or(bad);
    }
    if word == "subgraph" {
        let rest = line[word.len()..].trim();
        let named = rest.find('[').filter(|at| *at > 0 && rest.ends_with(']'));
        let (id, said) = named.map_or((rest, rest), |at| (rest[..at].trim(), &rest[at + 1..rest.len() - 1]));
        flow.groups.push(Group { id: id.trim_matches('"').into(), label: label(said), group: open.last().copied() });
        open.push(flow.groups.len() - 1);
        return Ok(());
    }
    if LOOKS.contains(&word) && word.len() < line.len() {
        return Ok(());
    }
    let mut read = Read { flow, group: open.last().copied(), rest: line };
    let mut from = read.nodes().ok_or(bad)?;
    while !read.rest.trim_start().is_empty() {
        let link = read.link().ok_or(bad)?;
        let to = read.nodes().ok_or(bad)?;
        // Each of some leads to each of others: one line can say more than all the others.
        if read.flow.edges.len() + from.len() * to.len() > MOST.1 {
            return Err(Why::Large);
        }
        for (one, other) in from.iter().flat_map(|one| to.iter().map(move |other| (*one, *other))) {
            read.flow.edges.push(Edge { from: End::Node(one), to: End::Node(other), ..link.clone() });
        }
        from = to;
    }
    Ok(())
}

struct Read<'a, 'b> {
    flow: &'b mut Flow,
    group: Option<usize>,
    rest: &'a str,
}

impl<'a> Read<'a, '_> {
    fn skip(&mut self, count: usize) -> &'a str {
        let (skipped, rest) = self.rest.split_at(count);
        self.rest = rest;
        skipped
    }

    /// Some steps, with `&` between.
    fn nodes(&mut self) -> Option<Vec<usize>> {
        let mut nodes = vec![self.node()?];
        while let Some(rest) = self.rest.trim_start().strip_prefix('&') {
            self.rest = rest;
            nodes.push(self.node()?);
        }
        Some(nodes)
    }

    fn node(&mut self) -> Option<usize> {
        self.rest = self.rest.trim_start();
        let count = id(self.rest);
        let name = self.skip(count);
        if name.is_empty() {
            return None;
        }
        let known = self.flow.nodes.iter().position(|node| node.id == name);
        let at = known.unwrap_or_else(|| {
            let node = Node { id: name.into(), form: Form::Box, label: name.into(), group: self.group };
            self.flow.nodes.push(node);
            self.flow.nodes.len() - 1
        });
        if self.group.is_some() {
            self.flow.nodes[at].group = self.group;
        }
        if let Some((form, said)) = self.form()? {
            self.flow.nodes[at].form = form;
            self.flow.nodes[at].label = said;
        }
        if let Some(class) = self.rest.strip_prefix(":::") {
            self.rest = &class[id(class)..];
        }
        Some(at)
    }

    /// The form right after a name, with its label. Nothing at all when it has no end.
    fn form(&mut self) -> Option<Option<(Form, String)>> {
        if let Some(rest) = self.rest.strip_prefix("@{") {
            let (inside, after) = rest.split_once('}')?;
            self.rest = after;
            let field = |name: &str| {
                let (_, value) = inside.split_once(name)?;
                let value = value.trim_start().strip_prefix(':')?.trim_start();
                let quoted = value.strip_prefix('"').and_then(|value| value.split('"').next());
                Some(quoted.unwrap_or_else(|| value.split(',').next().unwrap_or_default().trim()))
            };
            let form = field("shape").and_then(|name| NAMED.iter().find(|(known, _)| *known == name));
            let form = form.map_or(Form::Box, |(_, form)| *form);
            return Some(field("label").map(|said| (form, label(said))));
        }
        let mut opens = false;
        // A label may hold the end of another form: the one whose end comes first is meant, and of `((` and `(` the longer.
        let mut best: Option<(usize, usize, Form)> = None;
        for (begin, end, form) in FORMS {
            let Some(inside) = self.rest.strip_prefix(begin) else { continue };
            opens = true;
            let quoted = inside.trim_start().strip_prefix('"').and_then(|text| text.find('"'));
            let from = quoted.map_or(0, |at| inside.len() - inside.trim_start().len() + at + 2);
            let Some(at) = inside[from..].find(end).map(|at| at + from) else { continue };
            let to = begin.len() + at;
            if best.is_none_or(|(known, before, _)| to < before || to == before && begin.len() > known) {
                best = Some((begin.len(), to, form));
            }
        }
        match best {
            Some((begin, to, form)) => {
                let said = label(&self.rest[begin..to]);
                let end = FORMS.iter().find(|(open, _, known)| *known == form && open.len() == begin)?.1.len();
                self.skip(to + end);
                Some(Some((form, said)))
            }
            None if opens => None,
            None => Some(None),
        }
    }

    /// What leads from some steps to the next, without its ends.
    fn link(&mut self) -> Option<Edge> {
        self.rest = self.rest.trim_start();
        // A link can have a name of its own.
        if let Some((name, rest)) = self.rest.split_once('@')
            && !name.is_empty()
            && id(name) == name.len()
        {
            self.rest = rest;
        }
        let begin = self.rest.strip_prefix(['<', 'x', 'o']).map_or(Head::None, |_| head(self.rest));
        if begin != Head::None {
            self.skip(1);
        }
        let run = |text: &str| text.find(|sign: char| !"-=.~".contains(sign)).unwrap_or(text.len());
        let signs = self.skip(run(self.rest));
        let ink = match signs.get(..2)? {
            "--" => Ink::Line,
            "-." => Ink::Dotted,
            "==" => Ink::Thick,
            "~~" => Ink::Hidden,
            _ => return None,
        };
        let (mut signs, mut said, mut end) = (signs, "", self.end());
        // Its words stand in it: `-- so --> `.
        if signs.len() == 2 && end == Head::None {
            let close = match ink {
                Ink::Dotted => ".-",
                Ink::Thick => "==",
                _ => "--",
            };
            said = self.skip(self.rest.find(close)?);
            signs = self.skip(run(self.rest));
            end = self.end();
        }
        let length = match ink {
            Ink::Dotted => signs.matches('.').count(),
            _ => signs.len().saturating_sub(if end == Head::None { 2 } else { 1 }),
        };
        if let Some(text) = self.rest.trim_start().strip_prefix('|') {
            let (inside, rest) = text.split_once('|')?;
            (said, self.rest) = (inside, rest);
        }
        let ends = (End::Node(0), End::Node(0));
        let length = length.clamp(1, 6);
        Some(Edge { from: ends.0, to: ends.1, label: label(said), ink, heads: (begin, end), length })
    }

    /// The head at the end of a link: a letter is one only when no name begins with it.
    fn end(&mut self) -> Head {
        let head = head(self.rest);
        let letter = matches!(head, Head::Circle | Head::Cross);
        if head == Head::None || letter && self.rest[1..].starts_with(|sign: char| sign.is_alphanumeric()) {
            return Head::None;
        }
        self.skip(1);
        head
    }
}

fn head(text: &str) -> Head {
    match text.chars().next() {
        Some('<' | '>') => Head::Arrow,
        Some('x') => Head::Cross,
        Some('o') => Head::Circle,
        _ => Head::None,
    }
}

/// How long the name is that a text begins with. A dash is of a name only between two letters.
fn id(text: &str) -> usize {
    let mut signs = text.char_indices().peekable();
    let mut before = false;
    while let Some((at, sign)) = signs.next() {
        let next = signs.peek().is_some_and(|(_, next)| next.is_alphanumeric());
        let letter = sign.is_alphanumeric() || sign == '_';
        if !letter && !(before && next && "-./".contains(sign)) {
            return at;
        }
        before = letter;
    }
    text.len()
}

#[cfg(test)]
mod tests;
