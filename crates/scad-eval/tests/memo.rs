//! Results of functions are remembered. No program may be able to tell.

use scad_eval::{FontMetrics, MemoryFiles, Options, Session, TextMeasurer, TextMetrics, TextParams, evaluate};
use std::time::Instant;

struct NoFonts;

impl TextMeasurer for NoFonts {
    fn text_metrics(&self, _: &TextParams) -> TextMetrics {
        TextMetrics::default()
    }

    fn font_metrics(&self, _: &str, _: f64) -> FontMetrics {
        FontMetrics::default()
    }
}

fn log_of(files: &[(&str, &str)]) -> Vec<String> {
    let mut stored = MemoryFiles::default();
    files.iter().for_each(|(path, text)| stored.insert(path, text.as_bytes().to_vec()));
    let program = Session::default().load(files[0].0, &stored, &[]);
    let result = evaluate(&program, &stored, &NoFonts, &Options::default(), &|| false);
    result.messages.into_iter().map(|message| message.text).collect()
}

fn log(source: &str) -> Vec<String> {
    log_of(&[("main.scad", source)])
}

/// Work that makes a call worth remembering.
const WORK: &str = "function work() = len([for (i = [0:400]) i * 2]);\n";

#[test]
fn special_variables_of_the_caller_count() {
    let source = "
        function inner() = work() + $a + (is_undef($b) ? 0 : $b);
        function outer() = let ($a = $a * 10) inner() - work();
        module show() echo(outer());
        for (k = [1, 1, 2, 1]) let ($a = k) show();
        for (k = [1, 1, 2, 1]) let ($a = 1, $b = k) show();
        for (k = [1, 2]) let ($a = 1, $b = k) echo(let ($b = 5) outer());
        let ($a = 1) show();";
    let expected = [10, 10, 20, 10, 11, 11, 12, 11, 15, 15, 10].map(|value| value.to_string());
    assert_eq!(log(&format!("{WORK}{source}")), expected);
}

#[test]
fn arguments_are_compared_exactly() {
    let source = "
        function f(x, y = 1) = work() - work() + (is_list(x) ? len(x) : is_num(x) ? 1 / x : 7) + y;
        for (x = [0, 0, -0, [1, 2], [1, 3], \"a\", [], [[]]]) echo(f(x));
        for (i = [1:3]) echo(f(1), f(y = 1, x = 1), f(1, 2), f(1, $q = i));
        for (i = [1:3]) echo((function (g) work() - work() + g(i))(function (z) z * 2));";
    let text = log(&format!("{WORK}{source}"));
    let first = ["inf", "inf", "-inf", "3", "3", "8", "1", "2"];
    assert_eq!(text[..8], first);
    assert_eq!(text[8..11], ["2, 2, 3, 2"; 3]);
    assert_eq!(text[11..], ["2", "4", "6"]);
}

#[test]
fn what_a_function_does_happens_each_time() {
    let text = log(&format!("{WORK}function f() = echo(\"called\") work(); for (i = [0:3]) echo(f());"));
    assert_eq!(text, ["\"called\"", "401"].repeat(4));
    let text = log(&format!("{WORK}function f() = work() + undef; for (i = [0:3]) echo(f());"));
    assert_eq!(text.len(), 8, "{text:?}");
    let random = "function f() = work() * 0 + rands(0, 1, 1)[0]; echo(len([for (i = [0:9]) if (f() == f()) i]));";
    assert_eq!(log(&format!("{WORK}{random}")), ["0"]);
    let modules =
        "function f() = [work(), parent_module(0)]; module a() echo(f()); module b() echo(f()); a(); a(); b();";
    let expected = ["a", "a", "b"].map(|name| format!("[401, \"{name}\"]"));
    assert_eq!(log(&format!("{WORK}{modules}")), expected);
}

#[test]
fn variables_of_files_count_once_they_are_known() {
    let source = "function f() = work() * 0 + b; a = [for (i = [0:2]) f()]; b = 5; for (i = [0:2]) echo(a, f());";
    let text = log(&format!("{WORK}{source}"));
    let echoes: Vec<&String> = text.iter().filter(|line| line.starts_with('[')).collect();
    assert_eq!(echoes, ["[undef, undef, undef], 5"; 3]);
    // The variables of this file depend on who asks.
    let library = format!("{WORK}size = $s * 2;\nfunction f() = work() * 0 + size;");
    let main = "use <lib.scad>\nfunction g() = f(); for (s = [1, 1, 2, 1]) let ($s = s) echo(f(), g());";
    let expected = [2, 2, 4, 2].map(|value| format!("{value}, {value}"));
    assert_eq!(log_of(&[("main.scad", main), ("lib.scad", &library)]), expected);
}

#[test]
fn a_function_in_two_files_sees_the_variables_of_each() {
    let shared = format!("{WORK}function f() = work() * 0 + x;");
    let library = "include <shared.scad>\nx = 20;\nmodule b() echo(f(), f());";
    let main = "use <lib.scad>\ninclude <shared.scad>\nx = 10;\necho(f(), f(), f());\nb();\necho(f());";
    let text = log_of(&[("main.scad", main), ("lib.scad", library), ("shared.scad", &shared)]);
    assert_eq!(text, ["10, 10, 10", "20, 20", "10"]);
}

#[test]
fn long_texts_are_not_compared_for_little_work() {
    let source = "function big(n, s = \"x\") = n == 0 ? s : big(n - 1, str(s, s));
        s = [for (k = [1:100]) big(20)];
        function f(t) = work();
        echo(max([for (i = [1:2000]) f(s)]));";
    let start = Instant::now();
    assert_eq!(log(&format!("{WORK}{source}")), ["401"]);
    assert!(start.elapsed().as_secs() < 20);
}

#[test]
fn repeated_calls_are_fast() {
    let source = "function slow(n) = len([for (i = [0 : n]) for (j = [0:99]) i * j]);\necho(max([for (i = [0:20000]) slow(2000)]));";
    let start = Instant::now();
    assert_eq!(log(source), ["200100"]);
    // Without a memory this takes minutes.
    assert!(start.elapsed().as_secs() < 20);
}
