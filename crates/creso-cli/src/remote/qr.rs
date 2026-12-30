//! A QR code made of half blocks, two rows of modules per line.

use std::fmt::Write as _;

use creso_remote::QrMatrix;

/// The light border the standard asks for, and one that phones still read.
const BORDERS: [usize; 2] = [4, 2];
/// Lines below the code that have to be visible together with it.
const LINES_BELOW: usize = 3;

/// The code for `text`, or `None` when it does not fit into a terminal of `columns` and `rows`.
pub(super) fn draw(text: &str, (columns, rows): (u16, u16)) -> Option<String> {
    let matrix = QrMatrix::encode(text)
        .inspect_err(|err| tracing::warn!(%err, "Could not make a QR code"))
        .ok()?;
    let (columns, rows) = (usize::from(columns), usize::from(rows));
    let border = BORDERS.into_iter().find(|border| {
        let size = matrix.size + 2 * border;
        size <= columns && size.div_ceil(2) + LINES_BELOW <= rows
    })?;
    Some(lines(&matrix, border))
}

/// Black and white are fixed, so the colors of the terminal do not matter: the 16 basic ones
/// belong to its theme, the others are the same everywhere.
fn lines(matrix: &QrMatrix, border: usize) -> String {
    let size = matrix.size + 2 * border;
    let is_dark = |x: usize, y: usize| {
        let module = || {
            let row = matrix.modules.get(y.checked_sub(border)?)?;
            row.get(x.checked_sub(border)?).copied()
        };
        module().unwrap_or(false)
    };
    let color = |dark: bool| if dark { 16 } else { 231 };
    let mut text = String::new();
    for y in (0..size).step_by(2) {
        let mut before = None;
        for x in 0..size {
            let pair = (is_dark(x, y), is_dark(x, y + 1));
            if before.replace(pair) != Some(pair) {
                let (top, bottom) = (color(pair.0), color(pair.1));
                // Writing to a `String` cannot fail.
                let _ = write!(text, "\x1b[38;5;{top};48;5;{bottom}m");
            }
            text.push('▀');
        }
        text.push_str("\x1b[0m\n");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "http://192.168.178.123:4789/?pair=ABCD-1234";

    /// The modules as a terminal shows them, with the border.
    fn shown(text: &str) -> Vec<Vec<bool>> {
        let mut modules = Vec::new();
        for line in text.lines() {
            let (mut top, mut bottom) = (Vec::new(), Vec::new());
            let mut colors = (false, false);
            for part in line.split("\x1b[").skip(1) {
                let (codes, blocks) = part.split_once('m').unwrap_or_default();
                let codes: Vec<&str> = codes.split(';').collect();
                if let [_, _, over, _, _, under] = *codes {
                    colors = (over == "16", under == "16");
                }
                top.extend(blocks.chars().map(|_| colors.0));
                bottom.extend(blocks.chars().map(|_| colors.1));
            }
            modules.extend([top, bottom]);
        }
        modules
    }

    #[test]
    fn every_module_is_where_it_belongs() -> Result<(), Box<dyn std::error::Error>> {
        let matrix = QrMatrix::encode(URL)?;
        for border in BORDERS {
            let shown = shown(&lines(&matrix, border));
            let size = matrix.size + 2 * border;
            assert!(shown.len() == size.next_multiple_of(2) && size > 25);
            for (y, row) in shown.iter().enumerate() {
                assert_eq!(row.len(), size, "{y}");
                for (x, dark) in row.iter().enumerate() {
                    let inside = |at: usize| at.checked_sub(border).filter(|at| *at < matrix.size);
                    let module = inside(y).zip(inside(x)).and_then(|(y, x)| {
                        let row = matrix.modules.get(y)?;
                        row.get(x).copied()
                    });
                    assert_eq!(*dark, module.unwrap_or(false), "{x} {y}");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn the_border_shrinks_before_the_code_disappears() {
        let width = |size| draw(URL, size).map(|text| shown(&text).first().map_or(0, Vec::len));
        let usual = width((80, 24)).unwrap_or_default();
        assert!(usual > 30, "the usual size of a terminal is enough");
        let columns = u16::try_from(usual).unwrap_or_default();
        assert_eq!(width((columns, 60)), Some(usual));
        assert_eq!(width((columns - 1, 60)), Some(usual - 4));
        assert_eq!(width((columns - 5, 60)), None);
        assert_eq!(width((200, 10)), None);
    }
}
