use std::{collections::BTreeMap, ops::Range};

pub type Span = Range<usize>;

const INSTRUCTIONS: &[(&str, &str)] = &[
    (
        "jmp",
        "Jump to a label, optionally testing a condition first.",
    ),
    (
        "wait",
        "Stall until a GPIO, mapped pin or IRQ matches the requested state.",
    ),
    (
        "in",
        "Shift bits from a source into the input shift register.",
    ),
    (
        "out",
        "Shift bits from the output shift register to a destination.",
    ),
    ("push", "Transfer the input shift register to the RX FIFO."),
    ("pull", "Load the output shift register from the TX FIFO."),
    (
        "mov",
        "Copy a source to a destination, optionally inverting or reversing the bits.",
    ),
    ("irq", "Set, wait on or clear an interrupt flag."),
    (
        "set",
        "Write a 5-bit immediate to pins, pin directions, X or Y.",
    ),
    (
        "nop",
        "Consume an instruction cycle without changing register values.",
    ),
];
const DIRECTIVES: &[(&str, &str)] = &[
    (
        ".program",
        "Start a named PIO program with its own symbols.",
    ),
    (".define", "Give a constant expression a name."),
    (
        ".side_set",
        "Reserve instruction bits for side-set. Use opt for optional side-set.",
    ),
    (
        ".wrap_target",
        "Mark the first instruction of the hardware loop.",
    ),
    (".wrap", "Wrap after the preceding instruction."),
    (
        ".origin",
        "Specify the program's instruction memory offset.",
    ),
    (".word", "Emit a raw instruction word."),
    (".lang_opt", "Set an output language option."),
    (".pio_version", "Select the PIO instruction set version."),
];
const CONDITIONS: &[&str] = &["!x", "x--", "!y", "y--", "x!=y", "pin", "!osre"];
const SET: &[&str] = &["pins", "x", "y", "pindirs"];
const IN: &[&str] = &["pins", "x", "y", "null", "isr", "osr"];
const OUT: &[&str] = &["pins", "x", "y", "null", "pindirs", "pc", "isr", "exec"];
const MOV_DST: &[&str] = &[
    "pins",
    "x",
    "y",
    "pindirs",
    "exec",
    "pc",
    "isr",
    "osr",
    "rxfifo[y]",
];
const MOV_SRC: &[&str] = &[
    "pins",
    "x",
    "y",
    "null",
    "status",
    "isr",
    "osr",
    "rxfifo[y]",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Instruction,
    Directive,
    Register,
    Modifier,
    Label,
    Constant,
    Program,
    Number,
    Comment,
    Punctuation,
    Name,
}
#[derive(Debug, Clone)]
pub struct Token<'a> {
    pub span: Span,
    pub word: &'a str,
    pub kind: Kind,
}
impl Token<'_> {
    fn is(&self, s: &str) -> bool {
        self.word.eq_ignore_ascii_case(s)
    }
}
struct Line<'a> {
    start: usize,
    scope: usize,
    tokens: Vec<Token<'a>>,
    body: usize,
}
#[derive(Debug)]
pub struct Suggestion<'a> {
    pub label: &'a str,
    pub kind: Kind,
    pub help: &'a str,
}
pub struct File<'a> {
    lines: Vec<Line<'a>>,
    symbols: BTreeMap<(usize, &'a str), Token<'a>>,
    pub issues: Vec<(Span, &'static str)>,
}

fn number(s: &str) -> Option<u32> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else if let Some(bin) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        u32::from_str_radix(bin, 2).ok()
    } else {
        s.parse().ok()
    }
}
fn classify(s: &str) -> Kind {
    if s.starts_with('.') {
        Kind::Directive
    } else if number(s).is_some() {
        Kind::Number
    } else if INSTRUCTIONS
        .iter()
        .any(|(name, _)| s.eq_ignore_ascii_case(name))
    {
        Kind::Instruction
    } else if MOV_SRC
        .iter()
        .chain(MOV_DST)
        .any(|name| s.eq_ignore_ascii_case(name))
    {
        Kind::Register
    } else if CONDITIONS
        .iter()
        .chain(&[
            "gpio", "side", "opt", "block", "noblock", "iffull", "ifempty", "clear", "rel",
            "public", "prev", "next",
        ])
        .any(|name| s.eq_ignore_ascii_case(name))
    {
        Kind::Modifier
    } else {
        Kind::Name
    }
}
fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}
fn lex(line: &str, base: usize) -> Vec<Token<'_>> {
    let mut result = vec![];
    let mut chars = line.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        let tail = &line[i..];
        if c == ';' || tail.starts_with("//") {
            result.push(Token {
                span: base + i..base + line.len(),
                word: tail,
                kind: Kind::Comment,
            });
            break;
        }
        let is_word = ident(c) || c == '.' || c == '!';
        if is_word {
            while chars.next_if(|(_, ch)| ident(*ch)).is_some() {}
        }
        let end = chars.peek().map_or(line.len(), |x| x.0);
        let word = &line[i..end];
        result.push(Token {
            span: base + i..base + end,
            word,
            kind: if is_word {
                classify(word)
            } else {
                Kind::Punctuation
            },
        });
    }
    result
}

impl<'a> File<'a> {
    pub fn parse(src: &'a str) -> Self {
        let mut file = Self {
            lines: vec![],
            symbols: BTreeMap::new(),
            issues: vec![],
        };
        let mut scope = 0;
        let mut start = 0;
        let mut embedded = false;
        for raw in src.split('\n') {
            let line = raw.trim_end_matches('\r');
            let mut tokens =
                if embedded || (line.trim_start().starts_with('%') && line.contains('{')) {
                    embedded = !line.contains("%}");
                    vec![Token {
                        span: start..start + line.len(),
                        word: line,
                        kind: Kind::Comment,
                    }]
                } else {
                    lex(line, start)
                };
            let mut body = 0;
            let public = usize::from(tokens.first().is_some_and(|t| t.is("public")));
            if tokens.first().is_some_and(|t| t.is(".program")) {
                scope += 1;
                if let Some(t) = tokens.get_mut(1).filter(|t| t.kind != Kind::Comment) {
                    t.kind = Kind::Program;
                }
            } else if tokens.first().is_some_and(|t| t.is(".define")) {
                let index = if tokens.get(1).is_some_and(|t| t.is("public")) {
                    2
                } else {
                    1
                };
                if let Some(t) = tokens.get_mut(index).filter(|t| t.kind != Kind::Comment) {
                    file.define(scope, t, Kind::Constant);
                }
            } else if tokens.get(public + 1).is_some_and(|t| t.is(":")) {
                file.define(scope, &mut tokens[public], Kind::Label);
                body = public + 2;
            }
            file.lines.push(Line {
                start,
                scope,
                tokens,
                body,
            });
            start += raw.len() + 1;
        }
        file.check();
        file
    }

    fn define(&mut self, scope: usize, t: &mut Token<'a>, kind: Kind) {
        t.kind = kind;
        if self.symbols.insert((scope, t.word), t.clone()).is_some() {
            self.issues
                .push((t.span.clone(), "Duplicate symbol in this program"));
        }
    }
    fn line(&self, at: usize) -> &Line<'a> {
        &self.lines[self.lines.partition_point(|l| l.start <= at) - 1]
    }
    pub fn tokens(&self) -> impl Iterator<Item = &Token<'a>> {
        self.lines.iter().flat_map(|l| &l.tokens)
    }
    pub fn token(&self, at: usize) -> Option<&Token<'a>> {
        self.line(at).tokens.iter().find(|t| t.span.contains(&at))
    }
    pub fn definition(&self, t: &Token<'a>) -> Option<&Token<'a>> {
        let scope = self.line(t.span.start).scope;
        self.symbols
            .get(&(scope, t.word))
            .or_else(|| self.symbols.get(&(0, t.word)))
    }
    pub fn help(&self, t: &Token<'a>) -> Option<String> {
        if let Some(def) = self.definition(t) {
            let line = self.line(def.span.start);
            let value = line
                .tokens
                .iter()
                .filter(|v| v.span.start >= def.span.end && v.kind != Kind::Comment)
                .map(|v| v.word)
                .collect::<Vec<_>>()
                .join(" ");
            return Some(if def.kind == Kind::Constant {
                format!("Constant `{} = {}`", def.word, value.replace('`', ""))
            } else {
                format!("Label `{}`", def.word)
            });
        }
        let (_, description) = INSTRUCTIONS
            .iter()
            .chain(DIRECTIVES)
            .chain(&[(
                "side",
                "Drive the configured side-set pins with this instruction.",
            )])
            .find(|(name, _)| t.is(name))?;
        let line = self.line(t.span.start);
        if t.kind != Kind::Instruction || line.tokens.get(line.body)?.span != t.span {
            return Some(description.to_string());
        }
        let (_, delay) = line.parts();
        let timing = match delay {
            None => "1 cycle".to_string(),
            Some([value]) => match number(value.word) {
                Some(0) => "1 cycle".into(),
                Some(n @ 1..=31) => format!("{} cycles", n + 1),
                Some(_) => "invalid delay".into(),
                None => "1 cycle + delay expression".into(),
            },
            _ => "1 cycle + delay expression".into(),
        };
        Some(format!("{description}\n\n{timing}, excluding stalls."))
    }

    pub fn complete(&self, src: &'a str, at: usize) -> (Span, Vec<Suggestion<'a>>) {
        let line = self.line(at);
        if line
            .tokens
            .iter()
            .any(|t| t.kind == Kind::Comment && t.span.start <= at)
        {
            return (at..at, vec![]);
        }
        let fragment = line
            .tokens
            .iter()
            .find(|t| t.span.start < at && t.span.end >= at && t.kind != Kind::Punctuation);
        let span = fragment.map_or(at..at, |t| t.span.clone());
        let prefix = src[span.start..at].to_ascii_lowercase();
        let args: Vec<_> = line.tokens[line.body..]
            .iter()
            .filter(|t| t.span.end <= span.start && t.kind != Kind::Punctuation)
            .collect();
        let mut out = vec![];
        let mut add = |label: &'a str, kind, help: &'a str| {
            if label.to_ascii_lowercase().starts_with(&prefix) {
                out.push(Suggestion { label, kind, help })
            }
        };
        if args.is_empty() {
            for &(word, help) in INSTRUCTIONS.iter().chain(DIRECTIVES) {
                add(word, classify(word), help)
            }
        } else {
            let op = args[0].word.to_ascii_lowercase();
            let options: &[&str] = match (op.as_str(), args.len()) {
                ("jmp", 1) => CONDITIONS,
                ("set", 1) => SET,
                ("in", 1) => IN,
                ("out", 1) => OUT,
                ("mov", 1) => MOV_DST,
                ("mov", 2) => MOV_SRC,
                ("wait", 2) => &["gpio", "pin", "irq"],
                ("push", 1) => &["iffull", "block", "noblock"],
                ("pull", 1) => &["ifempty", "block", "noblock"],
                ("irq", 1) => &["set", "wait", "clear"],
                (".side_set", 2) => &["opt", "pindirs"],
                _ => &[],
            };
            for word in options {
                add(word, classify(word), "PIO operand")
            }
            let jump = op == "jmp"
                && (args.len() == 1 || {
                    let condition: String = src[args[0].span.end..span.start]
                        .chars()
                        .filter(|c| !c.is_whitespace() && *c != ',')
                        .collect();
                    CONDITIONS
                        .iter()
                        .any(|c| c.eq_ignore_ascii_case(&condition))
                });
            let value = matches!(
                (op.as_str(), args.len()),
                ("set" | "in" | "out", 2)
                    | (".word" | ".origin" | ".side_set", 1)
                    | ("wait", 3)
                    | ("irq", 1..=2)
            ) || args.last().is_some_and(|t| t.is("side"));
            if jump || value {
                for (&(scope, name), def) in &self.symbols {
                    if (scope == line.scope
                        || (scope == 0 && !self.symbols.contains_key(&(line.scope, name))))
                        && (jump || def.kind == Kind::Constant)
                    {
                        add(
                            name,
                            def.kind,
                            if def.kind == Kind::Label {
                                "Jump target"
                            } else {
                                "PIO constant"
                            },
                        );
                    }
                }
            }
            if args[0].kind == Kind::Instruction
                && !args.iter().any(|t| t.is("side"))
                && !jump
                && !value
                && options.is_empty()
            {
                add("side", Kind::Modifier, "Set side-set pins");
            }
        }
        (span, out)
    }

    fn check(&mut self) {
        let mut side = Some((0, false));
        let mut issues = vec![];
        for line in &self.lines {
            let (operands, delay) = line.parts();
            let args: Vec<_> = operands.iter().filter(|t| !t.is(",")).collect();
            let Some(op) = args.first() else { continue };
            if op.is(".program") {
                side = Some((0, false));
            }
            if op.is(".side_set") {
                let optional = args.iter().any(|t| t.is("opt"));
                side = args.get(1).and_then(|t| number(t.word)).and_then(|width| {
                    if width > 5 - u32::from(optional) {
                        issues.push((
                            op.span.clone(),
                            "Side-set and its optional flag must fit in five bits",
                        ));
                        None
                    } else {
                        Some((width, optional))
                    }
                });
            }
            if op.kind != Kind::Instruction {
                continue;
            }
            if op.is("set")
                && let Some(dst) = args.get(1)
            {
                if !SET.iter().any(|s| dst.is(s)) {
                    issues.push((dst.span.clone(), "SET expects pins, pindirs, X or Y"));
                }
                if let Some(v) = args.get(2)
                    && number(v.word).is_some_and(|n| n > 31)
                {
                    issues.push((v.span.clone(), "SET immediate must be in 0..31"));
                }
            }
            let split = args.iter().position(|t| t.is("side")).unwrap_or(args.len());
            if op.is("jmp") && split > 1 {
                let target = args[split - 1];
                if target.kind == Kind::Name && self.definition(target).is_none() {
                    issues.push((target.span.clone(), "Undefined jump target in this program"));
                }
            }
            if let Some((width, optional)) = side {
                if width > 0 && !optional && split == args.len() {
                    issues.push((op.span.clone(), "This program requires a side-set value"));
                }
                if width > 0
                    && let Some(v) = args.get(split + 1)
                    && number(v.word).is_some_and(|n| n >= 1 << width)
                {
                    issues.push((v.span.clone(), "Value exceeds the declared side-set width"));
                }
                let delay_bits = 5 - width - u32::from(optional);
                if let Some([value]) = delay
                    && number(value.word).is_some_and(|n| n >= 1 << delay_bits)
                {
                    issues.push((
                        value.span.clone(),
                        "Delay exceeds the bits available after side-set",
                    ));
                }
            }
        }
        self.issues.extend(issues);
    }
}

impl<'a> Line<'a> {
    fn parts(&self) -> (&[Token<'a>], Option<&[Token<'a>]>) {
        let body = &self.tokens[self.body..];
        let end = body
            .iter()
            .position(|t| t.kind == Kind::Comment)
            .unwrap_or(body.len());
        let code = &body[..end];
        if code.last().is_some_and(|t| t.is("]"))
            && let Some(open) = code.iter().rposition(|t| t.is("["))
            && (open == 0 || !code[open - 1].is("rxfifo"))
        {
            return (&code[..open], Some(&code[open + 1..end - 1]));
        }
        (code, None)
    }
}
