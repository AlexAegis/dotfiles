use std::time::SystemTime;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    widgets::Tabs,
};

use crate::{
    command_center_page::CommandCenterPage,
    list_state::{DrawnPane, ListState},
    list_view,
};

pub fn draw(
    frame: &mut Frame,
    page: CommandCenterPage,
    state: &ListState,
    now: SystemTime,
    effects_millis: u64,
) -> Option<DrawnPane> {
    let [tab_bar_area, page_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(frame.area());
    let tab_bar = Tabs::new(CommandCenterPage::ALL.map(CommandCenterPage::label)).select(
        CommandCenterPage::ALL
            .iter()
            .position(|shown| *shown == page),
    );
    frame.render_widget(tab_bar, tab_bar_area);
    draw_page(frame, page_area, page, state, now, effects_millis)
}

pub fn draw_page(
    frame: &mut Frame,
    area: Rect,
    page: CommandCenterPage,
    state: &ListState,
    now: SystemTime,
    effects_millis: u64,
) -> Option<DrawnPane> {
    let drawn_pane = match page {
        CommandCenterPage::Queue => Some(list_view::draw(frame, area, state, now, effects_millis)),
    };
    state
        .effects()
        .float_ins()
        .draw(frame.buffer_mut(), area, effects_millis);
    drawn_pane
}
