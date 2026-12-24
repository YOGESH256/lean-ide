//! The sample chart plugin, run for real: the messages the shell would send go into the
//! program, and every line it writes back must be a message the shell understands, with a
//! drawing in it that can be painted.

use plugin::{Drawing, FromPlugin, Id, Manifest, Mark, Shape, ToPlugin};
use std::io::{BufRead, BufReader, Lines, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;

/// The plugin while it runs.
struct Chart {
    child: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
}

/// What the plugin said after one event: what its block shows, and its line for the status bar.
struct Answer {
    shapes: Vec<Shape>,
    status: String,
}

impl Chart {
    /// Starts the plugin as its `plugin.json` says, in its own folder, as the shell does.
    fn start() -> (Chart, Answer) {
        let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/chart");
        let manifest = Manifest::parse(&std::fs::read_to_string(folder.join("plugin.json")).unwrap()).unwrap();
        assert_eq!(manifest.blocks[0].id, "chart");
        let mut child = Command::new(&manifest.start[0]).args(&manifest.start[1..]).current_dir(&folder).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("python3 is needed for this test");
        let (input, output) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()).lines());
        let mut chart = Chart { child, input, output };
        let first = chart.tell(ToPlugin::Start { block: "chart".into(), project: None, data: None });
        (chart, first)
    }

    fn say(&mut self, message: ToPlugin) {
        writeln!(self.input, "{}", message.to_line()).unwrap();
    }

    /// Sends one event and reads the answer: everything up to the status, which is the last
    /// line of every answer. Every line must be a message.
    fn tell(&mut self, message: ToPlugin) -> Answer {
        self.say(message);
        let mut shapes = None;
        loop {
            let line = self.output.next().expect("the plugin stopped talking").unwrap();
            match FromPlugin::parse(&line).unwrap_or_else(|why| panic!("the plugin wrote {line:?}, which is no message: {why}")) {
                FromPlugin::Show { shapes: shown, .. } => shapes = Some(shown),
                FromPlugin::Status(status) => return Answer { shapes: shapes.expect("the plugin gave a status before it said what to show"), status },
                other => panic!("the chart has no reason to say {other:?}"),
            }
        }
    }

    fn click(&mut self, id: &str, at: Option<[f64; 2]>) -> Answer {
        self.tell(ToPlugin::Click { id: Id::text(id), row: None, at, inputs: vec![] })
    }

    /// Closing the input is how the plugin learns that it is over. It must end well, and
    /// must not have said anything that was not read as an answer.
    fn end(self) {
        let Chart { mut child, input, output } = self;
        drop(input);
        let left: Vec<String> = output.map(Result::unwrap).collect();
        assert!(left.is_empty(), "the plugin said more than it was asked: {left:?}");
        assert!(child.wait().unwrap().success());
    }
}

impl Answer {
    /// The one drawing the block shows, with the id its clicks are reported by.
    fn drawing(&self) -> (Arc<Drawing>, Option<Id>) {
        let mut found = self.shapes.iter().filter_map(|shape| if let Shape::Draw { drawing, id } = shape { Some((drawing.clone(), id.clone())) } else { None });
        let drawing = found.next().expect("the block shows no drawing");
        assert!(found.next().is_none(), "the block shows more than one drawing");
        drawing
    }

    /// The bars: the boxes on the drawing, from left to right as the plugin placed them.
    fn bars(&self) -> Vec<Mark> {
        self.drawing().0.marks.iter().filter(|mark| matches!(mark, Mark::Rect { .. })).cloned().collect()
    }

    /// The texts on the drawing.
    fn labels(&self) -> Vec<String> {
        self.drawing().0.marks.iter().filter_map(|mark| if let Mark::Text { text, .. } = mark { Some(text.clone()) } else { None }).collect()
    }
}

/// A place in the middle of a bar, where a person would click it.
fn middle(bar: &Mark) -> [f64; 2] {
    let Mark::Rect { x, y, width, height, .. } = bar else { panic!("{bar:?} is no bar") };
    [f64::from(x + width / 2.0), f64::from(y + height / 2.0)]
}

/// The numbers of the bars that differ between two answers.
fn changed(before: &[Mark], after: &[Mark]) -> Vec<usize> {
    assert_eq!(before.len(), after.len());
    (0..before.len()).filter(|&number| before[number] != after[number]).collect()
}

#[test]
fn the_chart_is_a_drawing_of_bars_with_labels_on_both_axes_and_a_button() {
    let (chart, first) = Chart::start();
    let (drawing, id) = first.drawing();
    assert_eq!(id, Some(Id::text("chart")), "without an id a click on the chart would not be told");
    assert_eq!((drawing.width, drawing.height), (400.0, 200.0));

    let bars = first.bars();
    assert_eq!(bars.len(), 7);
    for bar in &bars {
        let Mark::Rect { x, y, width, height, fill, .. } = bar else { unreachable!() };
        assert!(*x >= 0.0 && *y >= 0.0 && x + width <= drawing.width && y + height <= drawing.height, "{bar:?} reaches out of the drawing");
        assert!(*width > 0.0 && *height > 0.0 && fill.is_some());
    }
    // No bar is picked yet, so all are painted alike, and each stands to the right of the last.
    let Mark::Rect { fill: plain, .. } = &bars[0] else { unreachable!() };
    assert!(bars.iter().all(|bar| matches!(bar, Mark::Rect { fill, .. } if fill == plain)));
    assert!(bars.windows(2).all(|pair| middle(&pair[0])[0] < middle(&pair[1])[0]));

    let labels = first.labels();
    for label in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun", "0", "50", "100"] {
        assert!(labels.iter().any(|text| text == label), "the label {label:?} is missing from {labels:?}");
    }
    // The axis has lines to read the bars against.
    assert!(drawing.marks.iter().filter(|mark| matches!(mark, Mark::Line { .. })).count() >= 2);

    let button = |shape: &Shape| matches!(shape, Shape::Button { id, .. } if *id == Id::text("new"));
    assert!(first.shapes.iter().any(|shape| matches!(shape, Shape::Group { items, .. } if items.iter().any(button))), "there is no button for new numbers");
    assert_eq!(first.status, "");
    chart.end();
}

#[test]
fn a_click_on_a_bar_picks_it_and_a_click_beside_the_bars_picks_none() {
    let (mut chart, first) = Chart::start();
    let plain = first.bars();

    // The fourth bar is clicked: it changes, and no other does.
    let picked = chart.click("chart", Some(middle(&plain[3])));
    assert_eq!(changed(&plain, &picked.bars()), [3]);
    assert!(picked.status.starts_with("Thu: "), "the status is {:?}", picked.status);
    // Its number is written above it, and is the one the status bar gives.
    let value = picked.status.trim_start_matches("Thu: ");
    assert!(picked.labels().iter().any(|text| text == value), "the value {value:?} is not on the chart");
    assert_eq!(picked.labels().len(), first.labels().len() + 1);

    // Another bar: that one is picked now, and the fourth looks as it did at first.
    let other = chart.click("chart", Some(middle(&plain[0])));
    assert_eq!(changed(&plain, &other.bars()), [0]);
    assert_eq!(changed(&picked.bars(), &other.bars()), [0, 3]);
    assert!(other.status.starts_with("Mon: "));

    // Something this plugin has no use for must not upset it, nor make it answer.
    chart.say(ToPlugin::Save { file: "/somewhere/calc.py".into() });
    chart.say(ToPlugin::Check { id: Id::number(1), done: true });

    // A click in the corner of the drawing is on no bar: every bar is plain again.
    let none = chart.click("chart", Some([2.0, 2.0]));
    assert_eq!(none.bars(), plain);
    assert_eq!(none.labels(), first.labels());
    assert_eq!(none.status, "");
    chart.end();
}

#[test]
fn the_button_makes_new_numbers_and_forgets_the_bar_that_was_picked() {
    let (mut chart, first) = Chart::start();
    let picked = chart.click("chart", Some(middle(&first.bars()[5])));
    assert!(picked.status.starts_with("Sat: "));

    let fresh = chart.click("new", None);
    let bars = fresh.bars();
    assert_eq!(bars.len(), 7);
    // Seven numbers from 5 to 100 do not come out the same twice.
    assert!(!changed(&first.bars(), &bars).is_empty(), "the numbers are the ones from before");
    // Nothing is picked: all bars are painted alike again, and the status is empty.
    let Mark::Rect { fill: plain, .. } = &bars[0] else { unreachable!() };
    assert!(bars.iter().all(|bar| matches!(bar, Mark::Rect { fill, .. } if fill == plain)));
    assert_eq!(fresh.status, "");
    chart.end();
}
