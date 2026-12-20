use openidea_plugin::{
    Position,
    diagnostics::DiagnosticsProvider,
    hover::HoverProvider,
    providers::{Document, Providers},
    syntax::{Highlight, SyntaxProvider},
};
use pio_assembly::Pio;

fn doc(text: &str) -> Document {
    Document {
        text: text.into(),
        path: "/test.pio".into(),
        language: "pio".into(),
        ..Default::default()
    }
}

fn suggestions(text: &str) -> Vec<String> {
    Pio.completion(
        &doc(text),
        openidea_plugin::text::position(text, text.len()),
        None,
    )
    .into_iter()
    .map(|item| item.label)
    .collect()
}

const SAMPLE: &str = ".define GLOBAL 3\n.program ROW\n.define HPW 5\nsync: nop\n.program FRAME\n.define VS 2\nsync: set x, VS\njmp x-- sync";

#[test]
fn scoped_symbols_and_forward_references() {
    let d = doc(SAMPLE);
    let at = Position::new(7, 9);
    assert_eq!(Pio.definition(&d, at)[0].range.start, Position::new(6, 0));
    assert!(
        Pio.hover(&d, Position::new(6, 14))
            .unwrap()
            .markdown
            .contains("2")
    );
    let options = suggestions(&format!("{SAMPLE}\nset y, "));
    assert!(
        options.contains(&"GLOBAL".into())
            && options.contains(&"VS".into())
            && !options.contains(&"HPW".into())
    );
    let fwd = doc("jmp next\nnext: nop");
    assert_eq!(
        Pio.definition(&fwd, Position::new(0, 5))[0]
            .range
            .start
            .line,
        1
    );
}

#[test]
fn contextual_completion() {
    for (src, expected) in [
        (".wr", ".wrap_target"),
        ("no", "nop"),
        ("set ", "pindirs"),
        ("mov x, ", "osr"),
        ("wait 1 ", "irq"),
        ("foo: nop\njmp x-- f", "foo"),
        ("nop si", "side"),
    ] {
        assert!(suggestions(src).contains(&expected.to_string()), "{src}");
    }
    assert!(!suggestions("set ").contains(&"isr".into()));
    assert!(suggestions("set x, 0 ; ").is_empty());
    assert!(suggestions("// note").is_empty());
    let dot = Pio
        .completion(&doc(".wr"), Position::new(0, 3), None)
        .remove(0);
    assert_eq!(dot.replace.unwrap().start.character, 0);
}

#[test]
fn highlights_use_bytes_but_editor_positions_use_utf16() {
    let src = "; 🦀\r\n.program test\r\nloop: JMP loop side 0 [2] // 🧩";
    let tokens = Pio.highlights("pio", src);
    for (word, kind) in [
        ("; 🦀", Highlight::Comment),
        (".program", Highlight::Namespace),
        ("JMP", Highlight::Keyword),
        ("loop", Highlight::Label),
        ("2", Highlight::Number),
    ] {
        assert!(
            tokens
                .iter()
                .any(|t| &src[t.range.clone()] == word && t.kind == kind),
            "{word}"
        );
    }
    assert!(
        tokens
            .windows(2)
            .all(|w| w[0].range.end <= w[1].range.start)
    );
    assert!(
        Pio.hover(&doc(src), Position::new(2, 7))
            .unwrap()
            .markdown
            .contains("Jump")
    );
}

#[test]
fn errors_are_local() {
    assert!(Pio.diagnostics(&doc(SAMPLE)).is_empty());
    for invalid in [
        "jmp missing",
        "set x, 32",
        "set isr, 1",
        "loop: nop\nloop: nop",
        ".side_set 1 opt\nnop side 2",
    ] {
        assert!(!Pio.diagnostics(&doc(invalid)).is_empty(), "{invalid}");
    }
    assert!(
        Pio.diagnostics(&doc(".side_set 1 opt\nnop\njmp 0 side 1"))
            .is_empty()
    );
}

#[test]
fn course_file_when_provided() {
    let Ok(path) = std::env::var("PIO_SAMPLE") else {
        return;
    };
    let src = std::fs::read_to_string(path).unwrap();
    let d = doc(&src);
    assert_eq!(Pio.diagnostics(&d), vec![]);
    let mut targets = Vec::new();
    for (i, line) in src.lines().enumerate() {
        if let Some(column) = line.find("sync").filter(|_| line.contains("jmp")) {
            targets.push(
                Pio.definition(&d, Position::new(i as u32, column as u32))[0]
                    .range
                    .start
                    .line,
            );
        }
    }
    assert_eq!(targets.len(), 2);
    assert_ne!(targets[0], targets[1]);
}

#[test]
fn side_set_and_delay_share_five_bits() {
    for bad in [
        ".side_set 2\nnop",
        ".side_set 2 opt\nnop [4]",
        ".side_set 1 opt\nnop [8]",
        ".side_set 5 opt",
        "nop [32]",
        ".side_set 1\nnop side 2",
    ] {
        assert!(!Pio.diagnostics(&doc(bad)).is_empty(), "{bad}");
    }
    for good in [
        ".side_set 2 opt\nnop side 3 [3]",
        ".side_set 2\nnop side 0 [7]",
        ".side_set 1 opt\nnop [7]",
        "nop [31]",
    ] {
        assert!(Pio.diagnostics(&doc(good)).is_empty(), "{good}");
    }
}

#[test]
fn hover_reports_only_known_timing() {
    for (src, expected) in [
        ("wait 1 irq 0 [3]", "4 cycles"),
        ("nop", "1 cycle"),
        ("nop [DELAY]", "delay expression"),
        ("nop [0xffffffff]", "invalid delay"),
    ] {
        assert!(
            Pio.hover(&doc(src), Position::default())
                .unwrap()
                .markdown
                .contains(expected),
            "{src}"
        );
    }
}

#[test]
fn conditional_jump_and_embedded_code() {
    for condition in ["x--", "!osre", "x!=y", "x != y", "!x", "pin"] {
        let src = format!("again: nop\njmp {condition} a");
        assert!(suggestions(&src).contains(&"again".into()), "{condition}");
    }
    let src = "% c-sdk {\njmp missing\n%}\n.program main\nnop";
    assert!(Pio.diagnostics(&doc(src)).is_empty());
    assert!(suggestions("% c-sdk {\nse").is_empty());
}

#[test]
fn directives_use_distinct_theme_categories() {
    for (directive, expected) in [
        (".define", Highlight::Function),
        (".side_set", Highlight::Builtin),
        (".program", Highlight::Namespace),
        (".wrap_target", Highlight::Namespace),
        (".wrap", Highlight::Namespace),
        (".origin", Highlight::Attribute),
    ] {
        for word in [directive.to_owned(), directive.to_ascii_uppercase()] {
            let tokens = Pio.highlights("pio", &word);
            assert_eq!(tokens[0].kind, expected, "{word}");
            assert_eq!(tokens[0].range, 0..word.len());
        }
    }
}
