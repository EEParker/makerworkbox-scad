//! Keeps the columns of matrices that the author lined up.

use crate::items::{Item, Role};

/// Additional spaces before each item.
pub(crate) fn padding(source: &str, items: &[Item]) -> Vec<usize> {
    let mut padding = vec![0; items.len()];
    let closing = closing(items);
    for (open, item) in items.iter().enumerate() {
        if !item.is("[") {
            continue;
        }
        let mut rows: Vec<Row> = Vec::new();
        let mut start = open + 1;
        while start < closing[open] {
            let end = element_end(items, &closing, start, closing[open]);
            match row(source, items, &closing, start, end, open) {
                Some(row) if rows.first().is_none_or(|first| first.len() == row.len()) => rows.push(row),
                row => {
                    align(&rows, &mut padding);
                    rows = row.into_iter().collect();
                }
            }
            start = end + 1;
        }
        align(&rows, &mut padding);
    }
    padding
}

/// For every opening bracket, the item that closes it.
fn closing(items: &[Item]) -> Vec<usize> {
    let mut closing = vec![0; items.len()];
    let mut open = Vec::new();
    for (index, item) in items.iter().enumerate() {
        match item.role {
            Role::Open => open.push(index),
            Role::Close => closing[open.pop().unwrap_or_default()] = index,
            _ => {}
        }
    }
    closing
}

/// The comma or bracket that ends the element at `start`.
fn element_end(items: &[Item], closing: &[usize], start: usize, close: usize) -> usize {
    let mut index = start;
    while index < close && items[index].role != Role::Comma {
        index = if items[index].role == Role::Open { closing[index] + 1 } else { index + 1 };
    }
    index
}

type Row = Vec<Cell>;

struct Cell {
    first: usize,
    /// Where the cell is in the source, in characters after the bracket that opens the row.
    from: usize,
    to: usize,
    /// White space before the cell in the source.
    gap: usize,
    /// Length of the formatted cell.
    width: usize,
}

/// The cells of an element, if it is a list with a line of its own.
fn row(source: &str, items: &[Item], closing: &[usize], start: usize, end: usize, list: usize) -> Option<Row> {
    let start = (start..end).find(|index| !items[*index].is_comment())?;
    let begins_line = items[start].breaks > 0 || start == list + 1;
    let inner = &items[start + 1..end];
    if !items[start].is("[") || !begins_line || closing[start] + 1 != end || start + 2 >= end {
        return None;
    }
    if inner.iter().any(|item| item.breaks > 0 || item.is_comment()) {
        return None;
    }
    let mut row = Vec::new();
    let mut first = start + 1;
    while first < closing[start] {
        let end = element_end(items, closing, first, closing[start]);
        let cell = &items[first..end];
        let column = |offset: usize| source[items[start].start..offset].chars().count();
        row.push(Cell {
            first,
            from: column(cell.first()?.start),
            to: column(cell.last()?.end()),
            gap: cell.first()?.start - items[first - 1].end(),
            width: cell.iter().map(|item| item.text.chars().count()).sum::<usize>()
                + cell[1..].iter().filter(|item| item.space).count(),
        });
        first = end + 1;
    }
    Some(row)
}

fn align(rows: &[Row], padding: &mut [usize]) {
    let Some(first) = rows.first() else { return };
    // Rows that only happen to have the same lengths are not lined up.
    let is_even = |cells: &mut dyn Iterator<Item = &Cell>| {
        let mut gaps = cells.map(|cell| cell.gap);
        let first = gaps.next();
        gaps.all(|gap| Some(gap) == first)
    };
    if is_even(&mut rows.iter().map(|row| &row[0])) && is_even(&mut rows.iter().flat_map(|row| &row[1..])) {
        return;
    }
    let columns = || (0..first.len()).map(|column| rows.iter().map(move |row| &row[column]));
    let is_right = |column: usize| rows.iter().all(|row| row[column].to == first[column].to);
    let is_left = |column: usize| rows.iter().all(|row| row[column].from == first[column].from);
    let right: Vec<bool> = (0..first.len()).map(is_right).collect();
    if !(0..first.len()).all(|column| right[column] || is_left(column)) {
        return;
    }
    for (index, column) in columns().enumerate() {
        let width = column.clone().map(|cell| cell.width).max().unwrap_or_default();
        for (cell, row) in column.zip(rows) {
            if right[index] {
                padding[cell.first] += width - cell.width;
            } else if let Some(next) = row.get(index + 1) {
                padding[next.first] += width - cell.width;
            }
        }
    }
}
