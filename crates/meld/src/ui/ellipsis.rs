//! A one-line label that shortens itself with “…” to fit its width, like a
//! `Gtk.Label` with `set_ellipsize()`: file names keep both ends
//! ([`Mode::Middle`]), repository paths their end ([`Mode::Start`]), other
//! texts their start ([`Mode::End`]).
//!
//! The text is shaped once to find where each character ends; fitting it
//! to a width is then arithmetic ([`fit`]), checked by shaping the result.
//! Only the ends that can show are shaped ([`keep_for`] the width): a
//! commit subject can be thousands of characters long.

use std::borrow::Cow;

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::{self as core_text, Paragraph as _, paragraph};
use iced::advanced::widget::{self, Tree, tree};
use iced::advanced::{Widget, mouse};
use iced::widget::text;
use iced::{Color, Element, Font, Length, Pixels, Point, Rectangle, Renderer, Size, Theme};

const ELLIPSIS: &str = "…";

/// No character is narrower than this share of the font size (an `i` is
/// about a quarter of it)
const NARROWEST: f32 = 0.15;
/// The fewest characters measured from each end of a long text
const MIN_KEEP: usize = 256;
/// The most: wider than any screen, also for a label of unbounded width
const MAX_KEEP: usize = 4096;

/// How many characters to measure from each end of a text so that a label
/// `max` wide shows only measured ones; a power of two, so that resizing
/// rarely measures again
fn keep_for(max: f32, size: Pixels) -> usize {
    let chars = max / (size.0 * NARROWEST);
    if !chars.is_finite() {
        return MAX_KEEP;
    }
    (chars.ceil() as usize + 1)
        .next_power_of_two()
        .clamp(MIN_KEEP, MAX_KEEP)
}

/// Which part of the text gives way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Start,
    Middle,
    End,
}

/// How many characters to keep from the start and from the end of a text
/// whose character boundaries are at `edges` (`edges[i]` is how wide its
/// first `i` characters are, the last entry the whole text) so that it fits `max`
/// with an ellipsis `ellipsis` wide between them; `None` if it fits whole.
pub fn fit(edges: &[f32], ellipsis: f32, max: f32, mode: Mode) -> Option<(usize, usize)> {
    let count = edges.len().saturating_sub(1);
    let total = edges.last().copied().unwrap_or(0.0);
    if total <= max {
        return None;
    }
    let head = |n: usize| edges[n] - edges[0];
    let tail = |n: usize| total - edges[count - n];
    let room = max - ellipsis;
    let (mut h, mut t) = (0, 0);
    match mode {
        Mode::End => {
            while h < count && head(h + 1) <= room {
                h += 1;
            }
        }
        Mode::Start => {
            while t < count && tail(t + 1) <= room {
                t += 1;
            }
        }
        Mode::Middle => loop {
            // Grow the narrower side first, so that both ends show about
            // as much
            let grow_head = h + t < count && head(h + 1) + tail(t) <= room;
            let grow_tail = h + t < count && head(h) + tail(t + 1) <= room;
            match (grow_head, grow_tail) {
                (true, true) if head(h) <= tail(t) => h += 1,
                (true, true) => t += 1,
                (true, false) => h += 1,
                (false, true) => t += 1,
                (false, false) => break,
            }
        },
    }
    Some((h, t))
}

/// `content` with the middle cut out: `head` characters, “…”, and the last
/// `tail` characters; spaces next to the ellipsis are dropped.
pub fn shortened(content: &str, head: usize, tail: usize) -> String {
    let chars: Vec<char> = content.chars().collect();
    let tail = tail.min(chars.len().saturating_sub(head));
    let start: String = chars[..head].iter().collect();
    let end: String = chars[chars.len() - tail..].iter().collect();
    format!("{}{ELLIPSIS}{}", start.trim_end(), end.trim_start())
}

/// How many characters `mode` measures from the start and from the end,
/// `keep` from each end that can show.
fn ends(mode: Mode, keep: usize) -> (usize, usize) {
    match mode {
        Mode::End => (keep, 0),
        Mode::Start => (0, keep),
        Mode::Middle => (keep, keep),
    }
}

/// The part of `content` that `mode` measures (see [`ends`]); `None` when
/// that is all of it.
fn kept(content: &str, mode: Mode, keep: usize) -> Option<String> {
    let (head, tail) = ends(mode, keep);
    let count = content.chars().count();
    if count <= head.saturating_add(tail) {
        return None;
    }
    let mut kept: String = content.chars().take(head).collect();
    kept.extend(content.chars().skip(count - tail));
    Some(kept)
}

/// [`fit`] for a text of which only [`kept`] was measured: it never shows
/// whole, and neither end reaches past what was measured of it.
fn fit_kept(edges: &[f32], ellipsis: f32, max: f32, mode: Mode, keep: usize) -> (usize, usize) {
    let (head, tail) = ends(mode, keep);
    match fit(edges, ellipsis, max, mode) {
        Some((h, t)) => (h.min(head), t.min(tail)),
        None => (head, tail),
    }
}

pub struct Ellipsized<'a> {
    content: Cow<'a, str>,
    mode: Mode,
    size: Option<Pixels>,
    font: Option<Font>,
    width: Length,
    max_width: f32,
    color: Option<Color>,
    style: Option<fn(&Theme) -> text::Style>,
}

/// `content` on one line, shortened per `mode` when it doesn't fit.
pub fn ellipsized<'a>(content: impl Into<Cow<'a, str>>, mode: Mode) -> Ellipsized<'a> {
    Ellipsized {
        content: content.into(),
        mode,
        size: None,
        font: None,
        width: Length::Shrink,
        max_width: f32::INFINITY,
        color: None,
        style: None,
    }
}

impl<'a> Ellipsized<'a> {
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.size = Some(size.into());
        self
    }

    pub fn font(mut self, font: Font) -> Self {
        self.font = Some(font);
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    /// The widest the label gets, also when given more room.
    pub fn max_width(mut self, max_width: f32) -> Self {
        self.max_width = max_width;
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    pub fn style(mut self, style: fn(&Theme) -> text::Style) -> Self {
        self.style = Some(style);
        self
    }
}

type Para = <Renderer as core_text::Renderer>::Paragraph;

/// What the text was shaped with.
struct Key {
    content: String,
    mode: Mode,
    size: Pixels,
    font: Font,
}

#[derive(Default)]
struct State {
    key: Option<Key>,
    /// Character boundaries of the measured text, and the ellipsis' width.
    edges: Vec<f32>,
    /// Whether only [`kept`] ends of the text were measured, `keep`
    /// characters each.
    cut: bool,
    keep: usize,
    ellipsis: f32,
    /// The width the text was last fitted to.
    fitted_to: Option<f32>,
    shown: paragraph::Plain<Para>,
}

fn one_line(content: &str, size: Pixels, font: Font) -> core_text::Text<&str, Font> {
    core_text::Text {
        content,
        bounds: Size::INFINITE,
        size,
        line_height: core_text::LineHeight::default(),
        font,
        align_x: core_text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: core_text::Shaping::Advanced,
        wrapping: core_text::Wrapping::None,
    }
}

/// Where each character of `content` starts, and where the text ends, as
/// read: `edges[i]` is how wide the first `i` characters are, also in
/// right-to-left text (whose characters are placed leftwards).
///
/// One pass over the glyphs (`grapheme_position` would walk the line
/// again for every character): the characters of a cluster, such as a
/// ligature, share its width.
fn edges(content: &str, size: Pixels, font: Font) -> Vec<f32> {
    let shaped = Para::with_text(one_line(content, size, font));
    // Byte offsets where the characters start
    let starts: Vec<usize> = content.char_indices().map(|(i, _)| i).collect();
    let count = starts.len();
    let mut widths = vec![0.0f32; count];
    if let Some(run) = shaped.buffer().layout_runs().next() {
        let glyphs = run.glyphs;
        let mut i = 0;
        while i < glyphs.len() {
            // A cluster: the glyphs of the same characters, e.g. a letter
            // and its accent
            let (start, end) = (glyphs[i].start, glyphs[i].end);
            let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
            while i < glyphs.len() && (glyphs[i].start, glyphs[i].end) == (start, end) {
                let glyph = &glyphs[i];
                let x = glyph.x + glyph.x_offset * glyph.font_size;
                left = left.min(x);
                right = right.max(x + glyph.w);
                i += 1;
            }
            let first = starts.partition_point(|&b| b < start);
            let last = starts.partition_point(|&b| b < end).min(count);
            if first < last {
                let share = (right - left).max(0.0) / (last - first) as f32;
                for width in &mut widths[first..last] {
                    *width += share;
                }
            }
        }
    }
    let mut edges = Vec::with_capacity(count + 1);
    let mut total = 0.0f32;
    edges.push(total);
    for width in widths {
        total += width;
        edges.push(total);
    }
    if let Some(last) = edges.last_mut() {
        *last = last.max(shaped.min_width());
    }
    edges
}

/// `(head, tail)` with `dropped` characters taken off, one at a time from
/// the longer end (from the start when they are as long)
fn dropped(head: usize, tail: usize, dropped: usize) -> (usize, usize) {
    let dropped = dropped.min(head + tail);
    // The longer end first, down to the other's length
    let even = head.abs_diff(tail).min(dropped);
    let (mut head, mut tail) = if head >= tail {
        (head - even, tail)
    } else {
        (head, tail - even)
    };
    // Then both by turns
    let rest = dropped - even;
    if rest > 0 {
        head -= rest.div_ceil(2);
        tail -= rest / 2;
    }
    (head, tail)
}

/// The longest `(head, tail)`, shortened as [`dropped`] does, that `fits`:
/// the sum of the characters' widths is a guess, as shaping the shortened
/// text can come out wider. A binary search, so that a bad guess costs a
/// few shapings, not one per character.
fn shorten(head: usize, tail: usize, mut fits: impl FnMut(usize, usize) -> bool) -> (usize, usize) {
    if fits(head, tail) {
        return (head, tail);
    }
    // Dropping `low` characters is too few, `high` enough
    let (mut low, mut high) = (0, head + tail);
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        let (h, t) = dropped(head, tail, middle);
        if fits(h, t) {
            high = middle;
        } else {
            low = middle;
        }
    }
    dropped(head, tail, high)
}

impl Ellipsized<'_> {
    /// Measure the text, or `keep` characters from each end that shows
    fn measure(&self, state: &mut State, keep: usize, size: Pixels, font: Font) {
        let measured = kept(&self.content, self.mode, keep);
        state.cut = measured.is_some();
        state.keep = keep;
        state.edges = edges(measured.as_deref().unwrap_or(&self.content), size, font);
        state.ellipsis = Para::with_text(one_line(ELLIPSIS, size, font)).min_width();
        state.key = Some(Key {
            content: self.content.to_string(),
            mode: self.mode,
            size,
            font,
        });
        state.fitted_to = None;
    }
}

impl<'a, M> Widget<M, Theme, Renderer> for Ellipsized<'a> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        use iced::advanced::text::Renderer as _;
        let state = tree.state.downcast_mut::<State>();
        let size = self.size.unwrap_or_else(|| renderer.default_size());
        let font = self.font.unwrap_or_else(|| renderer.default_font());
        let same = state.key.as_ref().is_some_and(|key| {
            key.content == *self.content
                && key.mode == self.mode
                && key.size == size
                && key.font == font
        });
        let max = limits.max().width.min(self.max_width);
        let wanted = keep_for(max, size);
        if !same {
            self.measure(state, wanted, size, font);
        } else if state.cut && state.keep < wanted {
            // Wider than the measured ends
            self.measure(state, wanted, size, font);
        }
        // Narrower letters than thought: all that was measured fits
        while state.cut
            && state.keep < MAX_KEEP
            && fit(&state.edges, state.ellipsis, max, self.mode).is_none()
        {
            self.measure(state, (state.keep * 2).min(MAX_KEEP), size, font);
        }
        if state.fitted_to != Some(max) {
            state.fitted_to = Some(max);
            let fitted = if state.cut {
                Some(fit_kept(
                    &state.edges,
                    state.ellipsis,
                    max,
                    self.mode,
                    state.keep,
                ))
            } else {
                fit(&state.edges, state.ellipsis, max, self.mode)
            };
            let shown = match fitted {
                None => self.content.to_string(),
                Some((head, tail)) => {
                    let (head, tail) = shorten(head, tail, |head, tail| {
                        let shown = shortened(&self.content, head, tail);
                        Para::with_text(one_line(&shown, size, font)).min_width() <= max
                    });
                    shortened(&self.content, head, tail)
                }
            };
            state.shown =
                paragraph::Plain::new(one_line(&shown, size, font).with_content(shown.clone()));
        }
        let text_size = state.shown.min_bounds();
        let height = text_size
            .height
            .max(core_text::LineHeight::default().to_absolute(size).0);
        let width = if self.width == Length::Shrink || !max.is_finite() {
            text_size.width.min(max)
        } else {
            max
        };
        layout::Node::new(limits.resolve(self.width, Length::Shrink, Size::new(width, height)))
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::text::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let color = self
            .color
            .or_else(|| self.style.and_then(|s| s(theme).color))
            .unwrap_or(style.text_color);
        let bounds = layout.bounds();
        let top = bounds.y + (bounds.height - state.shown.min_bounds().height) / 2.0;
        renderer.fill_paragraph(
            state.shown.raw(),
            Point::new(bounds.x, top),
            color,
            *viewport,
        );
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        operation.text(None, layout.bounds(), &self.content);
    }
}

impl<'a, M: 'a> From<Ellipsized<'a>> for Element<'a, M> {
    fn from(label: Ellipsized<'a>) -> Self {
        Element::new(label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Edges of `n` characters 10 px wide each.
    fn even(n: usize) -> Vec<f32> {
        (0..=n).map(|i| i as f32 * 10.0).collect()
    }

    #[test]
    fn texts_that_fit_stay_whole() {
        assert_eq!(fit(&even(5), 10.0, 50.0, Mode::Middle), None);
        assert_eq!(fit(&even(0), 10.0, 0.0, Mode::End), None);
    }

    #[test]
    fn each_mode_keeps_its_end() {
        // 10 characters, 100 px, into 65 px: 55 px for text besides "…"
        assert_eq!(fit(&even(10), 10.0, 65.0, Mode::End), Some((5, 0)));
        assert_eq!(fit(&even(10), 10.0, 65.0, Mode::Start), Some((0, 5)));
        assert_eq!(fit(&even(10), 10.0, 65.0, Mode::Middle), Some((3, 2)));
        // No room at all: only the ellipsis
        assert_eq!(fit(&even(10), 10.0, 5.0, Mode::Middle), Some((0, 0)));
    }

    #[test]
    fn middle_balances_by_width_not_count() {
        // A wide first character: the end side gets the extra characters
        let edges = [0.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0];
        assert_eq!(fit(&edges, 10.0, 80.0, Mode::Middle), Some((1, 3)));
    }

    #[test]
    fn shortened_texts_join_both_ends() {
        assert_eq!(shortened("generate_build.py", 6, 5), "genera…ld.py");
        assert_eq!(shortened("one two three", 4, 0), "one…");
        assert_eq!(shortened("one two three", 0, 6), "…three");
        assert_eq!(shortened("abc", 2, 5), "ab…c");
        assert_eq!(shortened("", 0, 0), "…");
    }

    #[test]
    fn edges_are_where_the_shaped_characters_start() {
        let (size, font) = (Pixels(13.0), Font::DEFAULT);
        for content in [
            "",
            "generate_build.py",
            "office affine",
            "naïve café",
            "日本語 text",
        ] {
            let shaped = Para::with_text(one_line(content, size, font));
            let count = content.chars().count();
            let mut expected: Vec<f32> = (0..=count)
                .map(|i| shaped.grapheme_position(0, i).map_or(0.0, |p| p.x))
                .collect();
            for i in 1..expected.len() {
                expected[i] = expected[i].max(expected[i - 1]);
            }
            if let Some(last) = expected.last_mut() {
                *last = last.max(shaped.min_width());
            }
            let edges = edges(content, size, font);
            assert_eq!(edges.len(), expected.len(), "{content}");
            for (i, (got, want)) in edges.iter().zip(&expected).enumerate() {
                assert!((got - want).abs() < 0.5, "{content}: {i}: {got} vs {want}");
            }
        }
    }

    #[test]
    fn right_to_left_characters_have_their_widths() {
        let (size, font) = (Pixels(13.0), Font::DEFAULT);
        let content = "שלום עולם, מה שלומך היום";
        let edges = edges(content, size, font);
        let width = Para::with_text(one_line(content, size, font)).min_width();
        assert_eq!(edges.len(), content.chars().count() + 1);
        assert!(edges.windows(2).all(|pair| pair[0] <= pair[1]));
        // The first half reads about half as wide as the whole
        let half = edges[edges.len() / 2];
        assert!(
            half > width * 0.3 && half < width * 0.7,
            "{half} of {width}"
        );
        assert!((edges[edges.len() - 1] - width).abs() < 0.5);
    }

    #[test]
    fn dropping_takes_from_the_longer_end_then_by_turns() {
        // As one at a time would: (5, 2) → (4, 2) (3, 2) (2, 2) (1, 2) (1, 1) (0, 1) (0, 0)
        let steps: Vec<_> = (0..=8).map(|k| dropped(5, 2, k)).collect();
        assert_eq!(
            steps,
            [
                (5, 2),
                (4, 2),
                (3, 2),
                (2, 2),
                (1, 2),
                (1, 1),
                (0, 1),
                (0, 0),
                (0, 0)
            ]
        );
        assert_eq!(dropped(2, 5, 3), (2, 2));
        assert_eq!(dropped(0, 0, 3), (0, 0));
    }

    #[test]
    fn shortening_searches_instead_of_trying_each_length() {
        let mut tries = 0;
        // 1000 characters 1 px wide into 100 px
        let fits = |h: usize, t: usize| {
            tries += 1;
            h + t <= 100
        };
        assert_eq!(shorten(1000, 0, fits), (100, 0));
        assert!(tries <= 12, "{tries} tries");
        assert_eq!(shorten(3, 3, |_, _| true), (3, 3));
        assert_eq!(shorten(3, 3, |h, t| h + t == 0), (0, 0));
        assert_eq!(shorten(40, 40, |h, t| h + t <= 31), (15, 16));
    }

    #[test]
    fn long_texts_are_measured_at_the_ends_that_show() {
        const KEEP: usize = 1024;
        let long: String = (0..3 * KEEP)
            .map(|i| char::from(b'a' + (i % 26) as u8))
            .collect();
        assert_eq!(kept("short", Mode::Middle, KEEP), None);
        let end = kept(&long, Mode::End, KEEP).unwrap();
        assert_eq!(end, long[..KEEP]);
        let start = kept(&long, Mode::Start, KEEP).unwrap();
        assert_eq!(start, long[2 * KEEP..]);
        let middle = kept(&long, Mode::Middle, KEEP).unwrap();
        assert_eq!(middle, format!("{}{}", &long[..KEEP], &long[2 * KEEP..]));
        // A cut text never shows whole, and its ends stay in what was measured
        assert_eq!(
            fit_kept(&even(4), 10.0, 100.0, Mode::Middle, KEEP),
            (KEEP, KEEP)
        );
        assert_eq!(fit_kept(&even(10), 10.0, 65.0, Mode::End, KEEP), (5, 0));
        // Narrow characters up to a wide last one: the start side would
        // grow into the measured end
        let mut wide_last: Vec<f32> = (0..2 * KEEP).map(|i| i as f32).collect();
        wide_last.push(2.0 * KEEP as f32 + 2000.0);
        assert_eq!(
            fit_kept(&wide_last, 10.0, 1500.0, Mode::Middle, KEEP),
            (KEEP, 0)
        );
        // A label of any width: no more than the ends that can show
        assert_eq!(kept(&long, Mode::End, usize::MAX), None);
    }

    #[test]
    fn the_ends_measured_are_as_long_as_the_width_holds() {
        // 480 px of 11 px text holds at most 291 of the narrowest letters
        assert_eq!(keep_for(480.0, Pixels(11.0)), 512);
        assert_eq!(keep_for(4000.0, Pixels(13.0)), 4096);
        assert_eq!(keep_for(0.0, Pixels(13.0)), MIN_KEEP);
        assert_eq!(keep_for(f32::INFINITY, Pixels(13.0)), MAX_KEEP);
        assert_eq!(keep_for(100_000.0, Pixels(13.0)), MAX_KEEP);
        assert_eq!(keep_for(100.0, Pixels(0.0)), MAX_KEEP);
    }
}
