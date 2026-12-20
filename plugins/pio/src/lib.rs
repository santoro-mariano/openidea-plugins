use openidea_plugin::{
    Diagnostic, Error, Invocation, Location, Plugin, Position, Range, Severity,
    diagnostics::DiagnosticsProvider,
    hover::{Hover, HoverProvider},
    providers::{CompletionItem, CompletionKind, Document, Providers},
    register_plugin,
    syntax::{Highlight, SyntaxProvider, Token},
    text,
};
use pio_analysis::{File, Kind, Span};

#[derive(Default)]
pub struct Pio;

impl Plugin for Pio {
    fn run_command(
        &mut self,
        _: &str,
        _: &Invocation,
        _: Option<&str>,
    ) -> Result<Option<String>, Error> {
        Ok(None)
    }
}

fn range(src: &str, span: Span) -> Range {
    Range::new(
        text::position(src, span.start),
        text::position(src, span.end),
    )
}

fn directive_highlight(word: &str) -> Highlight {
    if word.eq_ignore_ascii_case(".define") {
        Highlight::Function
    } else if word.eq_ignore_ascii_case(".side_set") {
        Highlight::Builtin
    } else if [".program", ".wrap_target", ".wrap"]
        .iter()
        .any(|name| word.eq_ignore_ascii_case(name))
    {
        Highlight::Namespace
    } else {
        Highlight::Attribute
    }
}

impl SyntaxProvider for Pio {
    fn highlights(&mut self, _: &str, src: &str) -> Vec<Token> {
        let file = File::parse(src);
        file.tokens()
            .filter(|t| !t.span.is_empty())
            .map(|t| {
                let kind = match t.kind {
                    Kind::Name => file.definition(t).map_or(Kind::Name, |def| def.kind),
                    other => other,
                };
                Token {
                    range: t.span.clone(),
                    kind: match kind {
                        Kind::Instruction => Highlight::Keyword,
                        Kind::Directive => directive_highlight(t.word),
                        Kind::Register => Highlight::Builtin,
                        Kind::Modifier => Highlight::Operator,
                        Kind::Label => Highlight::Label,
                        Kind::Constant => Highlight::Constant,
                        Kind::Program => Highlight::Namespace,
                        Kind::Number => Highlight::Number,
                        Kind::Comment => Highlight::Comment,
                        Kind::Punctuation => Highlight::Punctuation,
                        Kind::Name => Highlight::Variable,
                    },
                }
            })
            .collect()
    }
}

impl Providers for Pio {
    fn completion(&mut self, doc: &Document, at: Position, _: Option<&str>) -> Vec<CompletionItem> {
        let src = &doc.text;
        let Some(offset) = text::offset(src, at) else {
            return vec![];
        };
        let file = File::parse(src);
        let (span, items) = file.complete(src, offset);
        let replace = range(src, span);
        items
            .into_iter()
            .map(|item| {
                let mut result = CompletionItem::new(
                    item.label,
                    match item.kind {
                        Kind::Label => CompletionKind::Reference,
                        Kind::Constant => CompletionKind::Constant,
                        Kind::Register => CompletionKind::Variable,
                        _ => CompletionKind::Keyword,
                    },
                );
                result.detail = Some(item.help.into());
                result.replace = Some(replace);
                result
            })
            .collect()
    }
    fn definition(&mut self, doc: &Document, at: Position) -> Vec<Location> {
        let file = File::parse(&doc.text);
        text::offset(&doc.text, at)
            .and_then(|i| file.token(i))
            .and_then(|t| file.definition(t))
            .map(|def| Location {
                path: doc.path.clone(),
                range: range(&doc.text, def.span.clone()),
            })
            .into_iter()
            .collect()
    }
}

impl HoverProvider for Pio {
    fn hover(&mut self, doc: &Document, at: Position) -> Option<Hover> {
        let file = File::parse(&doc.text);
        let token = file.token(text::offset(&doc.text, at)?)?;
        Some(Hover::new(file.help(token)?).range(range(&doc.text, token.span.clone())))
    }
}

impl DiagnosticsProvider for Pio {
    fn diagnostics(&mut self, doc: &Document) -> Vec<Diagnostic> {
        File::parse(&doc.text)
            .issues
            .into_iter()
            .take(100)
            .map(|(span, message)| {
                Diagnostic::new(range(&doc.text, span), Severity::Error, message)
            })
            .collect()
    }
}

register_plugin!(Pio, syntax, providers, hover, diagnostics);
