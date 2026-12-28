//! The real language helpers, told of changes part by part. A helper that misses a letter
//! somewhere has every name below it in the wrong place, so after many changes all over a file
//! it is asked where the names are. A helper that is not on this computer is passed over.

use super::{News, news};
use lsp::{Client, Event, Suggestions, Symbol, Target};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use text::{Buffer, Pos, Snapshot};

/// A language, as far as this test needs it. `N` in a line stands for a number.
struct Tongue {
    helper: &'static [&'static str],
    file: &'static str,
    id: &'static str,
    /// Written at the top of the file.
    head: &'static str,
    /// A function on one line, named `fun_N`, with an emoji before it: each letter put in there
    /// moves the function along its line, and the helper must count it right.
    function: &'static str,
    /// How the function itself starts on that line.
    begins: &'static str,
    /// A line that declares nothing; with letters that are longer in one way of counting than
    /// in another, and signs that some programs take for a line end.
    filler: &'static str,
    /// A call of `fun_N`, and the start of its name being typed, each on a line of its own.
    call: &'static str,
    typing: &'static str,
}

const PYTHON: Tongue = Tongue {
    helper: &["pyright-langserver", "--stdio"],
    file: "main.py",
    id: "python",
    head: "import os\n",
    function: "\"😀\"; fun_N = lambda x: x + N",
    begins: "fun_",
    filler: "# 😀 é नमस्ते \u{2028} N \u{85} \u{c}",
    call: "print(fun_N(1))",
    typing: "fun_",
};

const TYPESCRIPT: Tongue = Tongue {
    helper: &["tsc", "--lsp", "--stdio"],
    file: "main.ts",
    id: "typescript",
    head: "export {};\n",
    function: "\"😀\"; function fun_N(x: number) { return x + N; }",
    begins: "function fun_",
    filler: "\"😀 é नमस्ते \u{2028} N \u{2029} \u{c}\";",
    call: "console.log(fun_N(1));",
    typing: "fun_",
};

const C: Tongue = Tongue {
    helper: &["clangd"],
    file: "main.c",
    id: "c",
    head: "int puts(const char *s);\n",
    function: "/*😀*/ int fun_N(int x) { return x + N; }",
    begins: "int fun_",
    filler: "// 😀 é नमस्ते \u{2028} N \u{85} \u{c}",
    call: "int called_N = sizeof(fun_N(1));",
    typing: "int more = fun_",
};

/// Numbers that look thrown by chance and are the same on every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % limit
    }
}

/// The helper with one open file, and what it was told of it.
struct Session {
    client: Client,
    events: Receiver<Event>,
    file: PathBuf,
    told: Snapshot,
    /// How many messages held only a part.
    parts: usize,
}

impl Session {
    fn tell(&mut self, buffer: &Buffer) {
        let now = buffer.snapshot();
        match news(Some(&self.told), &now) {
            News::None => {}
            News::Part(part) => {
                self.client.change_part(&self.file, &part);
                self.parts += 1;
            }
            News::Whole => panic!("the whole text would be sent"),
        }
        self.told = now;
    }

    /// Waits for the event that `wanted` takes something out of.
    fn wait<T>(&self, wanted: impl Fn(Event) -> Option<T>) -> Option<T> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let event = self.events.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()?;
            if let Some(found) = wanted(event) {
                return Some(found);
            }
        }
    }

    fn outline(&self) -> Vec<Symbol> {
        let asked = self.client.ask_outline(&self.file);
        self.wait(|event| if let Event::Outline { id, symbols } = event { (id == asked).then_some(symbols) } else { None }).expect("an outline")
    }

    fn definition(&self, place: (usize, usize)) -> Vec<Target> {
        let asked = self.client.ask_definition(&self.file, place);
        self.wait(|event| if let Event::Definition { id, targets } = event { (id == asked).then_some(targets) } else { None }).expect("a definition")
    }

    fn suggestions(&self, place: (usize, usize)) -> Suggestions {
        let asked = self.client.ask_suggestions(&self.file, place, &lsp::Why::Asked);
        self.wait(|event| if let Event::Suggestions { id, found } = event { (id == asked).then_some(found) } else { None }).expect("suggestions")
    }
}

/// A function in the file: its name, and the line and column it starts at.
type Function = (String, (usize, usize));

/// The functions in the text, as they stand there.
fn functions(buffer: &Buffer, tongue: &Tongue) -> Vec<Function> {
    let function = |(number, line): (usize, std::borrow::Cow<str>)| {
        let at = line.find(tongue.begins)?;
        let name: String = line[line.find("fun_")?..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        Some((name, (number, lsp::byte_to_utf16(&line, at))))
    };
    buffer.lines_from(0).enumerate().filter_map(function).collect()
}

/// The functions as the helper sees them.
fn functions_seen(symbols: Vec<Symbol>) -> Vec<Function> {
    let name = |symbol: &Symbol| symbol.name.split('(').next().unwrap_or_default().to_string();
    symbols.iter().map(|symbol| (name(symbol), symbol.start)).filter(|(name, _)| name.starts_with("fun_")).collect()
}

/// One change somewhere in the file, after which the program is still a program.
fn change(buffer: &mut Buffer, tongue: &Tongue, dice: &mut Dice, number: usize) {
    let line = 1 + dice.below(buffer.line_count() - 1);
    let written = |what: &str| what.replace('N', &number.to_string()) + "\n";
    match dice.below(7) {
        0 | 1 => { buffer.insert(Pos::new(line, 0), &written(tongue.function)); }
        2 => { buffer.insert(Pos::new(line, 0), &written(tongue.filler).repeat(1 + dice.below(4))); }
        // Whole lines gone.
        3 => { buffer.delete(Pos::new(line, 0)..Pos::new((line + 1 + dice.below(3)).min(buffer.line_count() - 1), 0)); }
        // A letter behind an emoji, in the middle of a line.
        4 => {
            let filler = (0..buffer.line_count()).cycle().skip(line).take(buffer.line_count()).find(|line| buffer.line(*line).contains('😀'));
            if let Some(line) = filler {
                let behind = buffer.line(line).find('😀').unwrap() + '😀'.len_utf8();
                buffer.replace(Pos::new(line, behind)..Pos::new(line, behind), "é😀");
            }
        }
        5 => { buffer.undo(); }
        _ => { buffer.redo(); }
    }
    buffer.break_undo_group();
}

fn follows_every_change(tongue: &Tongue) {
    let Some(program) = lsp::find_on_path(tongue.helper[0]) else { return println!("skipped: no {}", tongue.helper[0]) };
    let folder = std::env::temp_dir().join(format!("lean-parts-{}-{}", tongue.id, std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let root = folder.canonicalize().unwrap();
    let file = root.join(tongue.file);
    let lines = |what: &str, count: usize| (0..count).map(|i| what.replace('N', &i.to_string()) + "\n").collect::<String>();
    let mut buffer = Buffer::new(&format!("{}{}{}", tongue.head, lines(tongue.function, 30), lines(tongue.filler, 10)));
    std::fs::write(&file, buffer.text()).unwrap();

    let (sender, events) = channel();
    let args: Vec<String> = tongue.helper[1..].iter().map(|arg| arg.to_string()).collect();
    let mut client = Client::start(&program, &args, &root, move |event| drop(sender.send(event))).expect("the helper starts");
    client.open(&file, &buffer.text(), tongue.id);
    let mut session = Session { client, events, file, told: buffer.snapshot(), parts: 0 };
    let deadline = Instant::now() + Duration::from_secs(20);
    while !session.client.takes_parts() {
        assert!(Instant::now() < deadline, "{} does not say that it takes parts", tongue.helper[0]);
        std::thread::sleep(Duration::from_millis(20));
    }

    let mut dice = Dice(5);
    for number in 0..120 {
        // One to four changes between two messages, as in a pause of typing.
        for more in 0..=dice.below(4) {
            change(&mut buffer, tongue, &mut dice, 1000 + number * 10 + more);
        }
        session.tell(&buffer);
        // Every name, on the line it is on now.
        if number % 20 == 19 {
            assert_eq!(functions_seen(session.outline()), functions(&buffer, tongue), "after {number} messages to {}", tongue.helper[0]);
        }
    }

    // A call at the very end leads to where its function is now.
    let (name, place) = functions(&buffer, tongue).into_iter().nth(3).expect("some functions are left");
    let last = buffer.line_count() - 1;
    let call = tongue.call.replace("fun_N", &name).replace('N', "1");
    buffer.insert(Pos::new(last, 0), &format!("{call}\n"));
    session.tell(&buffer);
    let targets = session.definition((last, lsp::byte_to_utf16(&call, call.find(&name).unwrap() + 2)));
    let name_at = lsp::byte_to_utf16(buffer.line(place.0), buffer.line(place.0).find(&name).unwrap());
    assert_eq!(targets.iter().map(|target| target.place).collect::<Vec<_>>(), [(place.0, name_at)], "{name} by {}", tongue.helper[0]);

    // And a name being typed is completed with the functions there are.
    let typed = buffer.insert(Pos::new(last + 1, 0), tongue.typing);
    session.tell(&buffer);
    let suggested = session.suggestions((typed.line, typed.col));
    assert!(suggested.items.iter().any(|item| item.label.contains(&name)), "{} does not suggest {name}", tongue.helper[0]);
    println!("{}: {} parts sent, {} functions in place", tongue.helper[0], session.parts, functions(&buffer, tongue).len());
    drop(session);
    std::fs::remove_dir_all(Path::new(&folder)).unwrap();
}

#[test]
fn real_pyright_follows_every_change() {
    follows_every_change(&PYTHON);
}

#[test]
fn real_typescript_follows_every_change() {
    follows_every_change(&TYPESCRIPT);
}

#[test]
fn real_clangd_follows_every_change() {
    follows_every_change(&C);
}
