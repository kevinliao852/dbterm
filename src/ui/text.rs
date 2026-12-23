use ratatui::{Frame, layout::Rect, style::Stylize};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::saturating_u16;
use crate::editor::Editor;

pub(super) fn wrap(text: &str, width: u16) -> Vec<(usize, &str)> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut used = 0;
    for (i, grapheme) in text.grapheme_indices(true) {
        if matches!(grapheme, "\n" | "\r\n") {
            lines.push((start, &text[start..i]));
            start = i + grapheme.len();
            used = 0;
        } else {
            let cells = grapheme.width();
            if used + cells > width as usize && i > start {
                lines.push((start, &text[start..i]));
                start = i;
                used = 0;
            }
            used += cells;
        }
    }
    lines.push((start, &text[start..]));
    lines
}

pub(super) fn editor(frame: &mut Frame, area: Rect, editor: &Editor, placeholder: &str) {
    if area.is_empty() {
        return;
    }
    let text = editor.text();
    let caret = editor.cursor();
    let expanded;
    let (text, caret) = if text.contains('\t') {
        expanded = text.replace('\t', "    ");
        (
            expanded.as_str(),
            caret + 3 * text[..caret].matches('\t').count(),
        )
    } else {
        (text, caret)
    };
    if text.is_empty() {
        frame.render_widget(placeholder.dim(), area);
        frame.set_cursor_position((area.x, area.y));
        return;
    }
    if area.height == 1 {
        let mut start = caret;
        let mut col = 0;
        for (index, g) in text[..caret].grapheme_indices(true).rev() {
            let width = g.width();
            if g.ends_with('\n') || col + width >= usize::from(area.width) {
                break;
            }
            start = index;
            col += width;
        }
        frame.render_widget(text[start..].lines().next().unwrap_or_default(), area);
        frame.set_cursor_position((area.x + saturating_u16(col), area.y));
        return;
    }
    let lines = wrap(text, area.width - 1);
    let row = lines.partition_point(|(start, _)| *start <= caret) - 1;
    let col = text[lines[row].0..caret].width();
    let top = (row + 1).saturating_sub(area.height as usize);
    for ((_, line), rect) in lines.into_iter().skip(top).zip(area.rows()) {
        frame.render_widget(line, rect);
    }
    frame.set_cursor_position((
        area.x + saturating_u16(col),
        area.y + saturating_u16(row - top),
    ));
}
