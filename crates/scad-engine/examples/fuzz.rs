//! Runs damaged programs and damaged model files, and reports the ones that crash the engine.
//!
//! `cargo run --release -p scad-engine --example fuzz -- FOLDER [SECONDS] [SEED]`
//!
//! The input that is running is in `target/fuzz`, so it is still there when the process dies.

use scad_engine::{DiskFiles, Engine, Job, Options};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LONGEST_RUN: Duration = Duration::from_secs(1);
/// Large solids that take seconds to combine are fine.
const SLOW: Duration = Duration::from_secs(20);

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % limit.max(1)
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

const ODD_VALUES: &[&str] = &[
    "0",
    "-1",
    "1e300",
    "-1e300",
    "1e-300",
    "(0/0)",
    "(1/0)",
    "undef",
    "true",
    "\"\"",
    "\"é€😀\"",
    "[]",
    "[[]]",
    "[1,undef,\"a\"]",
    "[0:0:1]",
    "[0:1e9]",
    "4294967296",
    "9007199254740993",
    "0.1",
    "(function(x) x)",
];

fn collect(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            collect(&entry.path(), found);
        } else {
            found.push(entry.path());
        }
    }
}

/// Splits into names, numbers and single other characters.
fn tokens(source: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut in_word = false;
    for c in source.chars() {
        let word = c.is_alphanumeric() || matches!(c, '_' | '.' | '$');
        match tokens.last_mut() {
            Some(last) if word && in_word => last.push(c),
            _ => tokens.push(c.into()),
        }
        in_word = word;
    }
    tokens
}

fn damage_program(random: &mut Random, source: &str, other: &str) -> String {
    let (mut tokens, other) = (tokens(source), self::tokens(other));
    for _ in 0..=random.below(4) {
        let at = random.below(tokens.len());
        match random.below(6) {
            0 if !tokens.is_empty() => drop(tokens.remove(at)),
            1 if !tokens.is_empty() => tokens.insert(at, tokens[random.below(tokens.len())].clone()),
            2 => {
                let from = random.below(other.len());
                let piece = other[from..].iter().take(random.below(30)).cloned();
                tokens.splice(at..at, piece);
            }
            _ => {
                let numbers: Vec<usize> =
                    (0..tokens.len()).filter(|i| tokens[*i].starts_with(|c: char| c.is_ascii_digit())).collect();
                if !numbers.is_empty() {
                    let number = *random.pick(&numbers);
                    tokens[number] = (*random.pick(ODD_VALUES)).into();
                }
            }
        }
    }
    tokens.concat()
}

fn damage_file(random: &mut Random, data: &[u8]) -> Vec<u8> {
    let mut data = data.to_vec();
    for _ in 0..=random.below(5) {
        if data.is_empty() {
            break;
        }
        let at = random.below(data.len());
        match random.below(6) {
            0 => data.truncate(at),
            1 => data[at] = random.below(256) as u8,
            2 => data[at] = b'9',
            3 => {
                let end = (at + random.below(40)).min(data.len());
                let piece = data[at..end].to_vec();
                data.splice(at..at, piece);
            }
            4 => {
                let end = (at + random.below(20)).min(data.len());
                data.drain(at..end);
            }
            _ => {
                let end = (at + 4).min(data.len());
                data[at..end].fill(0xff);
            }
        }
    }
    data
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let folder = PathBuf::from(args.get(1).expect("the first argument is a folder with programs and model files"));
    let duration = Duration::from_secs(args.get(2).map_or(60, |text| text.parse().expect("seconds")));
    let mut random = Random(args.get(3).map_or(1, |text| text.parse().expect("a number")));

    let mut found = Vec::new();
    collect(&folder, &mut found);
    found.sort();
    let is_program = |path: &PathBuf| path.extension().is_some_and(|extension| extension == "scad");
    let (programs, models): (Vec<_>, Vec<_>) = found.into_iter().partition(is_program);
    let importable = ["stl", "off", "obj", "amf", "3mf", "svg", "dxf", "json", "png", "dat"];
    let models: Vec<_> = models
        .into_iter()
        .filter(|path| path.extension().is_some_and(|e| importable.iter().any(|known| e.eq_ignore_ascii_case(known))))
        .collect();

    let work = PathBuf::from("target/fuzz");
    std::fs::create_dir_all(&work).expect("a folder for the inputs");
    let mut engine = Engine::default();
    let (start, mut runs, mut crashes) = (Instant::now(), 0, 0);
    while start.elapsed() < duration {
        runs += 1;
        let (source, model) = if !models.is_empty() && random.below(3) == 0 {
            let path = random.pick(&models);
            let extension = path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            let model = damage_file(&mut random, &std::fs::read(path).unwrap_or_default());
            let source = match extension.as_str() {
                "png" | "dat" => format!("surface(\"model.{extension}\");"),
                "json" => "echo(import(\"model.json\"));".to_owned(),
                "svg" | "dxf" => format!("linear_extrude(2) import(\"model.{extension}\");"),
                _ => format!("difference() {{ import(\"model.{extension}\"); cube(3, center = true); }}"),
            };
            std::fs::write(work.join(format!("model.{extension}")), &model).expect("the input can be written");
            (source, Some((extension, model)))
        } else {
            let read = |path: &PathBuf| std::fs::read_to_string(path).unwrap_or_default();
            let (source, other) = (read(random.pick(&programs)), read(random.pick(&programs)));
            (damage_program(&mut random, &source, &other), None)
        };
        let path = work.join("input.scad");
        std::fs::write(&path, &source).expect("the input can be written");
        let began = Instant::now();
        let cancelled = || began.elapsed() > LONGEST_RUN;
        let path = path.to_string_lossy().replace('\\', "/");
        let options = Options::default();
        let job = Job { path: &path, files: &DiskFiles::new(), overrides: &[], options, cancelled: &cancelled };
        let crashed = std::panic::catch_unwind(AssertUnwindSafe(|| drop(engine.render(&job)))).is_err();
        let slow = began.elapsed() > SLOW;
        if crashed || slow {
            crashes += 1;
            let name = if crashed { "crash" } else { "slow" };
            println!("{name} {crashes}: {:?}", began.elapsed());
            std::fs::write(work.join(format!("{name}-{crashes}.scad")), &source).expect("the input can be written");
            if let Some((extension, model)) = model {
                std::fs::write(work.join(format!("{name}-{crashes}.{extension}")), model)
                    .expect("the input can be written");
            }
            engine = Engine::default();
        }
    }
    println!("{runs} runs, {crashes} problems");
    std::process::exit(i32::from(crashes > 0));
}
