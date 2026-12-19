use std::{
    ops::Range,
    sync::{Arc, Mutex, PoisonError},
};

use ratatui::{
    text::Line,
    widgets::{Paragraph, Wrap},
};

use crate::{
    Prompt,
    entry_text::detail,
    notification::{ListedNotification, view as notification_view},
};

#[derive(Debug)]
pub struct PaneLines {
    lines: Vec<Line<'static>>,
    rows: Vec<usize>,
    row_count: usize,
    title_index: usize,
}

#[derive(Debug, Default)]
pub struct PaneTextCache {
    last: Mutex<Option<CachedDetail>>,
}

#[derive(Debug)]
enum CachedKey {
    Prompt {
        listed: Box<Prompt>,
        has_badge_column: bool,
    },
    Notification(Box<ListedNotification>),
}

#[derive(Debug)]
struct CachedDetail {
    key: CachedKey,
    width: u16,
    text: Arc<PaneLines>,
}

impl PaneLines {
    #[must_use]
    pub fn wrap(lines: Vec<Line<'static>>, title_index: usize, width: u16) -> Self {
        let rows: Vec<usize> = lines
            .iter()
            .map(|line| {
                Paragraph::new(line.clone())
                    .wrap(Wrap { trim: false })
                    .line_count(width)
            })
            .collect();
        Self {
            row_count: rows.iter().sum(),
            lines,
            rows,
            title_index,
        }
    }

    #[must_use]
    pub fn row_count(&self) -> usize {
        self.row_count
    }

    #[must_use]
    pub fn title_rows(&self) -> Range<usize> {
        let Some(title_rows) = self.rows.get(self.title_index) else {
            return 0..0;
        };
        let start = self.rows[..self.title_index].iter().sum();
        start..start + title_rows
    }

    #[must_use]
    pub fn visible(&self, scroll: usize, height: usize) -> (Vec<Line<'static>>, u16) {
        let end = scroll + height;
        let mut shown = Vec::new();
        let mut first_row = 0;
        let mut line_start = 0;
        for (line, rows) in self.lines.iter().zip(&self.rows) {
            let line_end = line_start + rows;
            if line_end > scroll && line_start < end {
                if shown.is_empty() {
                    first_row = scroll.saturating_sub(line_start);
                }
                shown.push(line.clone());
            }
            if line_end >= end {
                break;
            }
            line_start = line_end;
        }
        (shown, u16::try_from(first_row).unwrap_or(u16::MAX))
    }
}

impl PaneTextCache {
    pub fn detail_of(&self, listed: &Prompt, has_badge_column: bool, width: u16) -> Arc<PaneLines> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(cached) = &*last
            && cached.width == width
            && matches!(
                &cached.key,
                CachedKey::Prompt {
                    listed: prev,
                    has_badge_column: prev_badge,
                } if *prev_badge == has_badge_column && prev.as_ref() == listed
            )
        {
            return Arc::clone(&cached.text);
        }
        let (lines, title_index) = detail(&listed.details, has_badge_column);
        let text = Arc::new(PaneLines::wrap(lines, title_index, width));
        *last = Some(CachedDetail {
            key: CachedKey::Prompt {
                listed: Box::new(listed.clone()),
                has_badge_column,
            },
            width,
            text: Arc::clone(&text),
        });
        text
    }

    pub fn notification_detail_of(
        &self,
        listed: &ListedNotification,
        width: u16,
    ) -> Arc<PaneLines> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(cached) = &*last
            && cached.width == width
            && matches!(&cached.key, CachedKey::Notification(prev) if prev.as_ref() == listed)
        {
            return Arc::clone(&cached.text);
        }
        let (lines, title_index) = notification_view::detail(&listed.notification);
        let text = Arc::new(PaneLines::wrap(lines, title_index, width));
        *last = Some(CachedDetail {
            key: CachedKey::Notification(Box::new(listed.clone())),
            width,
            text: Arc::clone(&text),
        });
        text
    }
}
