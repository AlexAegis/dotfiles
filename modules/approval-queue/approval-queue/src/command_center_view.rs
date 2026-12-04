use std::time::SystemTime;

use ratatui::{Frame, layout::Rect};

use crate::{
    command_center_page::CommandCenterPage,
    list_state::{DrawnPane, ListState},
    list_view,
};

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
