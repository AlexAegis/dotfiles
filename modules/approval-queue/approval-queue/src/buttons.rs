use std::time::Instant;

use rat_focus::{Focus, FocusBuilder, FocusFlag, Navigation};
use rat_widget::button::{Button, ButtonState};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::{Constraint, Flex, Layout, Margin, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType},
};

use crate::{
    button_effects::{BUTTON_FLASH_MILLIS, moving_border},
    button_looks::{ButtonLook, ButtonLooks},
    button_press::{ButtonPress, PressLook},
    effects,
    queue_item::ItemId,
};

pub(crate) const BUTTON_AREA_HEIGHT: u16 = 3;
pub(crate) const BUTTON_AREA_WIDTH: u16 = 2 * BUTTON_WIDTH + BUTTON_GAP;
pub(crate) const DISMISS_AREA_WIDTH: u16 = BUTTON_WIDTH;
const BUTTON_WIDTH: u16 = 11;
const BUTTON_GAP: u16 = 1;
const LIGHT_EDGE: Color = Color::White;
const DARK_EDGE: Color = Color::Black;
pub(crate) const GREY_TEXT: Color = Color::DarkGray;
pub(crate) const GREY_FACE: Color = Color::Gray;
const DECLINE_FILL: Color = Color::LightRed;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerButton {
    Approve,
    Decline,
}

impl AnswerButton {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Approve => "Approve",
            Self::Decline => "Decline",
        }
    }
}

/// Every interactive button shown in the command-center detail pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneButton {
    Approve,
    Decline,
    Dismiss,
}

impl From<AnswerButton> for PaneButton {
    fn from(button: AnswerButton) -> Self {
        match button {
            AnswerButton::Approve => Self::Approve,
            AnswerButton::Decline => Self::Decline,
        }
    }
}

impl PaneButton {
    #[must_use]
    pub fn as_answer(self) -> Option<AnswerButton> {
        match self {
            Self::Approve => Some(AnswerButton::Approve),
            Self::Decline => Some(AnswerButton::Decline),
            Self::Dismiss => None,
        }
    }

    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Approve => ("A", "pprove"),
            Self::Decline => ("D", "ecline"),
            Self::Dismiss => ("D", "ismiss"),
        }
    }

    fn colors(self, look: ButtonLook) -> (Style, Style) {
        let (foreground, background, pressed) = match (self, look) {
            (_, ButtonLook::Grey) => (GREY_TEXT, GREY_FACE, GREY_FACE),
            (Self::Approve, _) => (Color::Black, Color::Green, Color::LightGreen),
            (Self::Decline, _) => (Color::White, Color::Red, Color::LightRed),
            (Self::Dismiss, _) => (Color::Black, Color::Cyan, Color::LightCyan),
        };
        let base = Style::new().fg(foreground).bg(background);
        (base, base.bg(pressed))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ButtonMode {
    Prompt,
    Notification,
}

#[derive(Debug)]
pub(crate) struct AnswerButtons {
    list: FocusFlag,
    approve: ButtonState,
    decline: ButtonState,
    dismiss: ButtonState,
    chosen: AnswerButton,
    mode: ButtonMode,
    press: Option<ButtonPress>,
    look: PressLook,
}

impl Default for AnswerButtons {
    fn default() -> Self {
        let buttons = Self {
            list: FocusFlag::new(),
            approve: ButtonState::new(),
            decline: ButtonState::new(),
            dismiss: ButtonState::new(),
            chosen: AnswerButton::Approve,
            mode: ButtonMode::Prompt,
            press: None,
            look: PressLook::default(),
        };
        buttons.list.set(true);
        buttons
    }
}

impl AnswerButtons {
    pub(crate) fn focused(&self) -> Option<AnswerButton> {
        self.focused_pane().and_then(PaneButton::as_answer)
    }

    pub(crate) fn focused_pane(&self) -> Option<PaneButton> {
        [
            PaneButton::Approve,
            PaneButton::Decline,
            PaneButton::Dismiss,
        ]
        .into_iter()
        .find(|button| self.pane_state(*button).focus.get())
    }

    pub(crate) fn has_focus(&self) -> bool {
        self.focused_pane().is_some()
    }

    pub(crate) fn focus_button(&mut self, button: AnswerButton) {
        self.mode = ButtonMode::Prompt;
        self.chosen = button;
        self.dismiss.focus.set(false);
        self.focus().focus(self.pane_state(button.into()));
    }

    pub(crate) fn focus_dismiss(&mut self) {
        self.mode = ButtonMode::Notification;
        self.approve.focus.set(false);
        self.decline.focus.set(false);
        self.focus().focus(&self.dismiss);
    }

    pub(crate) fn focus_list(&mut self) {
        self.approve.focus.set(false);
        self.decline.focus.set(false);
        self.dismiss.focus.set(false);
        self.list.set(true);
    }

    pub(crate) fn focus_next_area(&mut self) {
        self.focus().next();
    }

    pub(crate) fn focus_previous_area(&mut self) {
        self.focus().prev();
    }

    pub(crate) fn press(&mut self, press: ButtonPress, now: Instant) {
        let id = press.id.clone();
        self.press = Some(press);
        self.update_pressed_look(Some(&id), now);
    }

    pub(crate) fn fire_held_press(&mut self, now: Instant) {
        if let Some(press) = &mut self.press {
            press.fire(now);
        }
    }

    pub(crate) fn cancel_held_press(&mut self) {
        if self.press.as_ref().is_some_and(ButtonPress::is_held) {
            self.press = None;
        }
    }

    pub(crate) fn update_pressed_look(&mut self, selected: Option<&ItemId>, now: Instant) {
        if self.press.as_ref().is_some_and(|press| press.is_over(now)) {
            self.press = None;
        }
        self.look = self
            .press
            .as_ref()
            .filter(|press| selected == Some(&press.id))
            .map_or_else(PressLook::default, |press| press.look_at(now));
        self.approve.armed = self.look.sunk == Some(PaneButton::Approve);
        self.decline.armed = self.look.sunk == Some(PaneButton::Decline);
        self.dismiss.armed = self.look.sunk == Some(PaneButton::Dismiss);
    }

    pub(crate) fn animates(&self) -> bool {
        self.press.is_some()
    }

    pub(crate) fn pressed(&self) -> Option<AnswerButton> {
        self.pressed_pane().and_then(PaneButton::as_answer)
    }

    pub(crate) fn pressed_pane(&self) -> Option<PaneButton> {
        [
            PaneButton::Approve,
            PaneButton::Decline,
            PaneButton::Dismiss,
        ]
        .into_iter()
        .find(|button| self.pane_state(*button).armed)
    }

    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, looks: ButtonLooks, now_millis: u64) {
        let [approve_area, decline_area] =
            Layout::horizontal([Constraint::Length(BUTTON_WIDTH); 2])
                .spacing(BUTTON_GAP)
                .flex(Flex::End)
                .areas(area);
        for (button, button_area) in [
            (AnswerButton::Approve, approve_area),
            (AnswerButton::Decline, decline_area),
        ] {
            self.draw_pane_button(
                frame,
                button_area,
                button.into(),
                looks.of_button(button),
                now_millis,
            );
        }
    }

    pub(crate) fn draw_dismiss(&self, frame: &mut Frame, area: Rect, now_millis: u64) {
        let [dismiss_area] = Layout::horizontal([Constraint::Length(BUTTON_WIDTH)])
            .flex(Flex::End)
            .areas(area);
        self.draw_pane_button(
            frame,
            dismiss_area,
            PaneButton::Dismiss,
            ButtonLook::Active,
            now_millis,
        );
    }

    fn draw_pane_button(
        &self,
        frame: &mut Frame,
        button_area: Rect,
        button: PaneButton,
        look: ButtonLook,
        now_millis: u64,
    ) {
        let state = self.pane_state(button);
        let shake = self
            .look
            .shake
            .filter(|(shaken, _)| *shaken == button)
            .map_or(0, |(_, offset)| offset);
        draw_button(frame, button_area, (button, look), state, shake);
        let buffer = frame.buffer_mut();
        if state.focus.get() {
            moving_border(buffer, button_area, now_millis);
        }
        if let Some((_, after)) = self.look.flash.filter(|(flashed, _)| *flashed == button) {
            effects::flash(
                buffer,
                button_area.inner(Margin::new(1, 1)),
                after,
                BUTTON_FLASH_MILLIS,
            );
        }
    }

    fn pane_state(&self, button: PaneButton) -> &ButtonState {
        match button {
            PaneButton::Approve => &self.approve,
            PaneButton::Decline => &self.decline,
            PaneButton::Dismiss => &self.dismiss,
        }
    }

    fn focus(&self) -> Focus {
        let mut builder = FocusBuilder::new(None);
        builder.widget(&self.list);
        match self.mode {
            ButtonMode::Prompt => {
                for button in [AnswerButton::Approve, AnswerButton::Decline] {
                    let navigation = if button == self.chosen {
                        Navigation::Regular
                    } else {
                        Navigation::Mouse
                    };
                    builder.widget_navigate(self.pane_state(button.into()), navigation);
                }
            }
            ButtonMode::Notification => {
                builder.widget_navigate(&self.dismiss, Navigation::Regular);
            }
        }
        builder.build()
    }
}

fn draw_button(
    frame: &mut Frame,
    area: Rect,
    (button, look): (PaneButton, ButtonLook),
    state: &ButtonState,
    shake: i8,
) {
    let (base, pressed) = button.colors(look);
    let (key, rest) = button.label();
    let indent = match (state.armed, shake) {
        (true, _) | (false, 1..) => "  ",
        (false, ..0) => "",
        (false, 0) => " ",
    };
    let label = Line::from(vec![
        Span::raw(indent),
        Span::styled(key, Style::new().add_modifier(Modifier::UNDERLINED)),
        Span::raw(rest),
    ]);
    let widget = Button::new(label)
        .left_aligned()
        .style(base)
        .focus_style(base.add_modifier(Modifier::BOLD))
        .armed_style(pressed)
        .block(Block::bordered().border_type(BorderType::Plain));
    frame.render_stateful_widget(widget, area, &mut state.clone());
    let buffer = frame.buffer_mut();
    let face = area.inner(Margin::new(1, 1));
    if state.armed {
        buffer.set_style(face, pressed);
    }
    if let ButtonLook::Filling(per_mille) = look {
        let filled = u32::from(face.width) * u32::from(per_mille) / 1000;
        buffer.set_style(
            Rect {
                width: u16::try_from(filled).unwrap_or(face.width),
                ..face
            },
            Style::new().bg(DECLINE_FILL),
        );
    }
    shade_border(buffer, area, state.armed);
}

fn shade_border(buffer: &mut Buffer, area: Rect, is_sunken: bool) {
    let (upper_left, lower_right) = if is_sunken {
        (DARK_EDGE, LIGHT_EDGE)
    } else {
        (LIGHT_EDGE, DARK_EDGE)
    };
    let right = area.right().saturating_sub(1);
    let bottom = area.bottom().saturating_sub(1);
    for position in area.positions() {
        let color = if position.x == right || position.y == bottom {
            lower_right
        } else if position.x == area.x || position.y == area.y {
            upper_left
        } else {
            continue;
        };
        buffer[position].set_fg(color);
    }
}
