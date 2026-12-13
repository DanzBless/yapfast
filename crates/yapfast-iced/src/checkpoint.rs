//! Screenshot-ready Discord Checkpoint recap modal (`GET /checkpoint`,
//! `POST /checkpoint/loot`).
//!
//! Renders a clean, self-contained Checkpoint poster card with zero UI clutter
//! inside the frame so users can either snip it directly (`Win+Shift+S`) or
//! use the outside action bar to copy/save a tightly cropped PNG.

use std::{cell::Cell, io::Cursor, time::Duration};

use iced::{
    Alignment, Background, Border, Color, Element, Length, Padding, Rectangle, Shadow, Task,
    Vector, gradient,
    widget::{Space, button, column, container, opaque, row, stack, text},
    window,
};
use yapfast_core::{
    application::Action,
    chat::{
        Checkpoint as CheckpointData, CheckpointEmoji, CheckpointFriend, CheckpointGame,
        CheckpointGuild,
    },
};

use crate::{
    after,
    app::{App, Message},
    controls::{self, lit_style},
    ctx::Ctx,
    elide::elide,
    fonts::{BOLD, MEDIUM, SEMIBOLD},
    pictures::{Face, Icon},
    style::{card_shadow, faded, round, rounded},
    widgets::{At, Hooks, Pic, Stateless, Wrap},
};

const CARD_MIN_WIDTH: f32 = 640.0;
const CARD_MAX_WIDTH: f32 = 790.0;
const ROOM: f32 = 36.0;

// Iconic Discord Checkpoint poster palette.
const BG_TOP: Color = Color::from_rgb(0.078, 0.090, 0.165);
const BG_BOTTOM: Color = Color::from_rgb(0.047, 0.055, 0.106);
const PANEL_BG: Color = Color::from_rgb(0.102, 0.118, 0.208);
const CHIP_BG: Color = Color::from_rgb(0.141, 0.161, 0.271);
const PANEL_EDGE: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.085,
};
const CARD_EDGE: Color = Color {
    r: 0.42,
    g: 0.48,
    b: 0.98,
    a: 0.45,
};
const INK_PRIMARY: Color = Color::from_rgb(0.973, 0.980, 0.992);
const INK_SECONDARY: Color = Color::from_rgb(0.796, 0.835, 0.902);
const INK_MUTED: Color = Color::from_rgb(0.557, 0.604, 0.725);

const ACCENT_BLURPLE: Color = Color::from_rgb(0.345, 0.396, 0.949);
const ACCENT_INDIGO: Color = Color::from_rgb(0.506, 0.549, 0.973);
const ACCENT_VIOLET: Color = Color::from_rgb(0.659, 0.333, 0.969);
const ACCENT_GOLD: Color = Color::from_rgb(0.961, 0.722, 0.255);
const ACCENT_SILVER: Color = Color::from_rgb(0.796, 0.835, 0.882);
const ACCENT_BRONZE: Color = Color::from_rgb(0.851, 0.569, 0.341);
const ACCENT_CYAN: Color = Color::from_rgb(0.220, 0.741, 0.973);
const ACCENT_EMERALD: Color = Color::from_rgb(0.204, 0.827, 0.600);
const ACCENT_AMBER: Color = Color::from_rgb(0.984, 0.749, 0.141);
const ACCENT_RED: Color = Color::from_rgb(0.973, 0.443, 0.443);

const BLURPLE_RGB: u32 = 0x5865f2;
const GOLD_RGB: u32 = 0xf5b841;

/// UI state for the Discord Checkpoint modal.
#[derive(Default)]
pub struct Checkpoint {
    pub open: bool,
    /// Exact logical bounds of the framed poster card from the most recent draw,
    /// used to tightly crop exported screenshots without the outside action bar.
    pub card_spot: Cell<Rectangle>,
    /// True while waiting on a window screenshot capture.
    pub capturing: bool,
    /// Brief status feedback shown under the action bar (e.g. "Copied!", "Saved ...").
    pub notice: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureTarget {
    Copy,
    Save,
}

#[derive(Clone, Debug)]
pub enum Event {
    Toggle,
    Open,
    Close,
    Refresh,
    ClaimLoot,
    Capture(CaptureTarget),
    Captured(CaptureTarget, window::Screenshot),
    Saved(Result<Option<String>, String>),
    ClearNotice,
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Toggle => {
            if app.checkpoint.open {
                update(app, Event::Close)
            } else {
                update(app, Event::Open)
            }
        }
        Event::Open => {
            app.checkpoint.open = true;
            app.checkpoint.notice = None;
            app.inbox = None;
            if app.client.state().checkpoint.data.is_none()
                && !app.client.state().checkpoint.loading
            {
                app.client.dispatch(Action::LoadCheckpoint);
            }
            app.dirty = true;
            app.sync()
        }
        Event::Close => {
            app.checkpoint.open = false;
            app.checkpoint.capturing = false;
            app.checkpoint.notice = None;
            app.dirty = true;
            Task::none()
        }
        Event::Refresh => {
            app.checkpoint.notice = None;
            app.client.dispatch(Action::LoadCheckpoint);
            app.dirty = true;
            app.sync()
        }
        Event::ClaimLoot => {
            app.checkpoint.notice = None;
            app.client.dispatch(Action::ClaimCheckpointLoot);
            app.dirty = true;
            app.sync()
        }
        Event::Capture(target) => {
            if app.checkpoint.capturing {
                return Task::none();
            }
            let Some(id) = app.shell.window else {
                app.checkpoint.notice = Some("Window capture isn't available right now.".into());
                return after(
                    Duration::from_secs(3),
                    Message::Checkpoint(Event::ClearNotice),
                );
            };
            app.checkpoint.capturing = true;
            app.checkpoint.notice = None;
            window::screenshot(id)
                .map(move |shot| Message::Checkpoint(Event::Captured(target, shot)))
        }
        Event::Captured(target, shot) => {
            app.checkpoint.capturing = false;
            let spot = app.checkpoint.card_spot.get();
            let frame = app.shell.frame;
            match crop_card_png(&shot, spot, frame) {
                Ok(png) => match target {
                    CaptureTarget::Copy => {
                        crate::desktop::desktop().copy_picture(png);
                        app.checkpoint.notice = Some("Screenshot copied to clipboard!".into());
                        after(
                            Duration::from_secs(3),
                            Message::Checkpoint(Event::ClearNotice),
                        )
                    }
                    CaptureTarget::Save => {
                        let name = suggested_filename(&app.account.username);
                        Task::perform(
                            async move {
                                let chosen = rfd::AsyncFileDialog::new()
                                    .set_title("Save Discord Checkpoint")
                                    .set_file_name(name)
                                    .add_filter("PNG image", &["png"])
                                    .save_file()
                                    .await;
                                let Some(chosen) = chosen else {
                                    return Ok(None);
                                };
                                let path = chosen.path().to_owned();
                                std::fs::write(&path, &png)
                                    .map_err(|error| format!("Could not save PNG: {error}"))?;
                                Ok(path
                                    .file_name()
                                    .map(|file| file.to_string_lossy().into_owned()))
                            },
                            |result| Message::Checkpoint(Event::Saved(result)),
                        )
                    }
                },
                Err(error) => {
                    app.checkpoint.notice = Some(error);
                    after(
                        Duration::from_secs(4),
                        Message::Checkpoint(Event::ClearNotice),
                    )
                }
            }
        }
        Event::Saved(result) => {
            match result {
                Ok(Some(file)) => {
                    app.checkpoint.notice = Some(format!("Saved {file}"));
                }
                Ok(None) => return Task::none(),
                Err(error) => {
                    app.checkpoint.notice = Some(error);
                }
            }
            after(
                Duration::from_secs(4),
                Message::Checkpoint(Event::ClearNotice),
            )
        }
        Event::ClearNotice => {
            app.checkpoint.notice = None;
            Task::none()
        }
    }
}

/// Every CDN picture URL visible inside the Checkpoint modal, for prefetching.
pub fn pictures(app: &App) -> Vec<String> {
    if !app.checkpoint.open {
        return Vec::new();
    }
    let Some(data) = app.client.state().checkpoint.data.as_deref() else {
        return Vec::new();
    };
    let mut urls = Vec::new();
    if let Some(avatar) = &app.account.avatar {
        urls.push(avatar.clone());
    }
    for game in data.top_games.iter().take(5) {
        if let Some(icon) = &game.icon {
            urls.push(icon.clone());
        }
    }
    for guild in data.top_guilds.iter().take(3) {
        if let Some(icon) = &guild.icon {
            urls.push(icon.clone());
        }
    }
    if let Some(sidekick) = &data.sidekick
        && !sidekick.user.avatar.is_empty()
    {
        urls.push(sidekick.user.avatar.clone());
    }
    for friend in data.top_users.iter().take(4) {
        if !friend.avatar.is_empty() {
            urls.push(friend.avatar.clone());
        }
    }
    for emoji in data.top_emojis.iter().take(5) {
        if let Some(picture) = &emoji.picture {
            urls.push(picture.clone());
        }
    }
    urls
}

/// The centered Checkpoint modal and its outside screenshot/action bar.
pub fn view<'a>(checkpoint: &'a Checkpoint, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    if !checkpoint.open {
        return None;
    }
    let width = (cx.look.window.width - ROOM * 2.0).clamp(CARD_MIN_WIDTH, CARD_MAX_WIDTH);
    let cp_state = &cx.state.checkpoint;

    let poster_body: Element<'a, Message> = if cp_state.loading && cp_state.data.is_none() {
        loading_card(cx)
    } else if let Some(error) = cp_state
        .error
        .as_deref()
        .filter(|_| cp_state.data.is_none())
    {
        error_card(cx, error)
    } else if let Some(data) = cp_state.data.as_deref() {
        if data.has_stats() {
            poster_content(cx, data, cp_state.claimed || data.has_character)
        } else {
            unavailable_card(cx, &data.availability)
        }
    } else {
        loading_card(cx)
    };

    let card = poster_frame(poster_body, width);
    let tracked_card: Element<'a, Message> = Wrap::new(card, Placed(&checkpoint.card_spot)).into();

    let bar = action_bar(checkpoint, cx, width);

    let mut content = column![tracked_card, bar]
        .spacing(12)
        .align_x(Alignment::Center);

    if let Some(notice) = checkpoint
        .notice
        .as_deref()
        .or(cp_state.claim_error.as_deref())
    {
        let is_err = cp_state.claim_error.is_some() && checkpoint.notice.is_none();
        let pill_bg = if is_err {
            faded(ACCENT_RED, 0.18)
        } else {
            faded(ACCENT_EMERALD, 0.18)
        };
        let pill_fg = if is_err { ACCENT_RED } else { ACCENT_EMERALD };
        content = content.push(
            container(text(notice).size(12).font(SEMIBOLD).color(pill_fg))
                .padding([5, 12])
                .style(move |_| container::Style {
                    background: Some(pill_bg.into()),
                    border: Border {
                        color: faded(pill_fg, 0.35),
                        width: 1.0,
                        radius: 999.0.into(),
                    },
                    ..Default::default()
                }),
        );
    }

    let scrim = cx.look.theme.token_colour("scrim", controls::DIM);
    let centered = container(crate::widgets::motion::grow(opaque(content)))
        .padding(ROOM / 2.0)
        .center(Length::Fill);

    Some(opaque(stack![
        controls::dimmed(Message::Checkpoint(Event::Close), scrim),
        centered,
    ]))
}

/// Outer poster container: dark obsidian-indigo gradient, top accent ribbon,
/// crisp luminous border, and drop shadow — zero buttons inside.
fn poster_frame<'a>(body: Element<'a, Message>, width: f32) -> Element<'a, Message> {
    let ribbon = container(Space::new())
        .width(Length::Fill)
        .height(4.0)
        .style(|_| container::Style {
            background: Some(Background::Gradient(
                gradient::Linear::new(iced::Degrees(90.0))
                    .add_stop(0.0, ACCENT_BLURPLE)
                    .add_stop(0.55, ACCENT_VIOLET)
                    .add_stop(1.0, ACCENT_GOLD)
                    .into(),
            )),
            ..Default::default()
        });

    let gradient_bg = Background::Gradient(
        gradient::Linear::new(iced::Degrees(145.0))
            .add_stop(0.0, BG_TOP)
            .add_stop(1.0, BG_BOTTOM)
            .into(),
    );

    container(column![ribbon, container(body).padding([18, 22])].width(Length::Fill))
        .width(width)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(gradient_bg),
            border: Border {
                color: CARD_EDGE,
                width: 1.25,
                radius: 16.0.into(),
            },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.55),
                offset: Vector::new(0.0, 12.0),
                blur_radius: 32.0,
            },
            ..Default::default()
        })
        .into()
}

fn poster_content<'a>(
    cx: Ctx<'a>,
    data: &'a CheckpointData,
    claimed: bool,
) -> Element<'a, Message> {
    let header = poster_header(cx, data);
    let metrics = hero_metrics_row(cx, data);

    let left_col = column![top_games_panel(cx, data), top_emojis_panel(cx, data)]
        .spacing(12)
        .width(Length::FillPortion(11));

    let right_col = column![top_servers_panel(cx, data), sidekick_panel(cx, data)]
        .spacing(12)
        .width(Length::FillPortion(10));

    let grid = row![left_col, right_col]
        .spacing(12)
        .align_y(Alignment::Start);

    let footer = poster_footer(cx, data, claimed);

    column![header, metrics, grid, footer]
        .spacing(14)
        .width(Length::Fill)
        .into()
}

fn poster_header<'a>(cx: Ctx<'a>, data: &'a CheckpointData) -> Element<'a, Message> {
    let display_name = if cx.account.name.is_empty() {
        "Discord User"
    } else {
        cx.account.name.as_str()
    };
    let handle = if cx.account.username.is_empty() {
        String::new()
    } else {
        format!("@{}", cx.account.username)
    };

    let avatar = cx.face(
        Face::new(cx.account.avatar.as_deref(), display_name, 54.0).ring(Some((
            BLURPLE_RGB,
            2.5,
            2.0,
        ))),
    );

    let badge = container(
        row![
            cx.look.glyph(Icon::Trophy, 12, ACCENT_GOLD),
            text("DISCORD CHECKPOINT")
                .size(10)
                .font(BOLD)
                .color(ACCENT_GOLD),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([3, 8])
    .style(|_| container::Style {
        background: Some(faded(ACCENT_GOLD, 0.14).into()),
        border: Border {
            color: faded(ACCENT_GOLD, 0.35),
            width: 1.0,
            radius: 999.0.into(),
        },
        ..Default::default()
    });

    let mut identity = column![
        badge,
        elide(display_name).size(22).font(BOLD).color(INK_PRIMARY),
    ]
    .spacing(3);
    if !handle.is_empty() {
        identity = identity.push(elide(handle).size(12).font(MEDIUM).color(INK_MUTED));
    }

    let left = row![avatar, identity]
        .spacing(14)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    let power_value = format_commas(data.power_level.round().max(0.0) as u64);
    let mut power_col = column![
        row![
            cx.look.glyph(Icon::Sparkles, 12, ACCENT_GOLD),
            text("POWER LEVEL").size(10).font(BOLD).color(ACCENT_GOLD),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        text(power_value).size(24).font(BOLD).color(INK_PRIMARY),
    ]
    .spacing(2)
    .align_x(Alignment::End);

    if let Some(pct) = format_percentile(data.power_percentile) {
        power_col = power_col.push(
            container(text(pct).size(11).font(BOLD).color(ACCENT_GOLD))
                .padding([2, 8])
                .style(|_| container::Style {
                    background: Some(faded(ACCENT_GOLD, 0.16).into()),
                    border: round(999.0),
                    ..Default::default()
                }),
        );
    }

    let power_badge = container(power_col)
        .padding([8, 14])
        .style(|_| container::Style {
            background: Some(Background::Gradient(
                gradient::Linear::new(iced::Degrees(135.0))
                    .add_stop(0.0, faded(ACCENT_BLURPLE, 0.22))
                    .add_stop(1.0, faded(ACCENT_GOLD, 0.14))
                    .into(),
            )),
            border: Border {
                color: faded(ACCENT_GOLD, 0.35),
                width: 1.0,
                radius: 12.0.into(),
            },
            ..Default::default()
        });

    row![left, power_badge]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

fn hero_metrics_row<'a>(cx: Ctx<'a>, data: &'a CheckpointData) -> Element<'a, Message> {
    let voice_sub = format_percentile(data.voice_percentile)
        .unwrap_or_else(|| format!("{} mins", format_commas(data.voice_minutes.round() as u64)));
    let msg_sub =
        format_percentile(data.messages_percentile).unwrap_or_else(|| "messages sent".to_owned());
    let games_sub = match format_percentile(data.total_days_played_percentile) {
        Some(pct) => format!("{} games · {pct}", data.total_games_played),
        None => format!("{} games played", data.total_games_played),
    };
    let emoji_sub =
        format_percentile(data.emojis_percentile).unwrap_or_else(|| "emojis sent".to_owned());

    row![
        metric_tile(
            cx,
            Icon::Voice,
            ACCENT_CYAN,
            "VOICE TIME",
            format_hours(data.voice_minutes),
            voice_sub,
        ),
        metric_tile(
            cx,
            Icon::Dm,
            ACCENT_INDIGO,
            "MESSAGES",
            format_commas(data.messages_sent),
            msg_sub,
        ),
        metric_tile(
            cx,
            Icon::Gamepad,
            ACCENT_EMERALD,
            "GAMING",
            format!("{} days", format_commas(data.total_days_played)),
            games_sub,
        ),
        metric_tile(
            cx,
            Icon::Smile,
            ACCENT_AMBER,
            "EMOJIS",
            format_commas(data.emojis_sent),
            emoji_sub,
        ),
    ]
    .spacing(10)
    .width(Length::Fill)
    .into()
}

fn metric_tile<'a>(
    cx: Ctx<'a>,
    icon: Icon,
    accent: Color,
    label: &'static str,
    value: String,
    sub: String,
) -> Element<'a, Message> {
    let head = row![
        cx.look.glyph(icon, 13, accent),
        text(label).size(10).font(BOLD).color(INK_MUTED),
    ]
    .spacing(5)
    .align_y(Alignment::Center);

    container(
        column![
            head,
            elide(value).size(20).font(BOLD).color(INK_PRIMARY),
            elide(sub).size(11).font(MEDIUM).color(accent),
        ]
        .spacing(3),
    )
    .padding([10, 12])
    .width(Length::FillPortion(1))
    .style(move |_| container::Style {
        background: Some(PANEL_BG.into()),
        border: Border {
            color: PANEL_EDGE,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn top_games_panel<'a>(cx: Ctx<'a>, data: &'a CheckpointData) -> Element<'a, Message> {
    let header = row![
        cx.look.glyph(Icon::Gamepad, 14, ACCENT_EMERALD),
        text("TOP GAMES")
            .size(11)
            .font(BOLD)
            .color(INK_MUTED)
            .width(Length::Fill),
        text("sessions").size(10).font(MEDIUM).color(INK_MUTED),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let max_sessions = data
        .top_games
        .iter()
        .take(5)
        .map(|game| game.sessions)
        .max()
        .unwrap_or(1)
        .max(1);

    let mut list = column![header].spacing(9);
    if data.top_games.is_empty() {
        list = list.push(
            text("No games recorded this year.")
                .size(12)
                .color(INK_MUTED),
        );
    } else {
        for (index, game) in data.top_games.iter().take(5).enumerate() {
            list = list.push(game_row(cx, index, game, max_sessions));
        }
    }

    panel_box(list.into())
}

fn game_row<'a>(
    cx: Ctx<'a>,
    index: usize,
    game: &'a CheckpointGame,
    max_sessions: u64,
) -> Element<'a, Message> {
    let rank_color = match index {
        0 => ACCENT_GOLD,
        1 => ACCENT_SILVER,
        2 => ACCENT_BRONZE,
        _ => INK_MUTED,
    };
    let rank = container(
        text(format!("#{}", index + 1))
            .size(11)
            .font(BOLD)
            .color(rank_color),
    )
    .width(22.0);

    let icon: Element<'a, Message> = match game
        .icon
        .as_deref()
        .and_then(|url| cx.picture(url, 28, 28, true))
    {
        Some(handle) => Pic::square(handle, 28.0).radius(7.0).into(),
        None => cx.avatar_tinted(None, &game.name, &game.id, 28.0, 7.0, 1.0),
    };

    let ratio = (game.sessions as f32 / max_sessions as f32).clamp(0.06, 1.0);
    let fill_portion = ((ratio * 1000.0).round() as u16).max(1);
    let empty_portion = 1000u16.saturating_sub(fill_portion);

    let bar_fill = container(Space::new())
        .width(Length::FillPortion(fill_portion))
        .height(4.0)
        .style(move |_| container::Style {
            background: Some(Background::Gradient(
                gradient::Linear::new(iced::Degrees(90.0))
                    .add_stop(0.0, ACCENT_BLURPLE)
                    .add_stop(
                        1.0,
                        if index == 0 {
                            ACCENT_GOLD
                        } else {
                            ACCENT_VIOLET
                        },
                    )
                    .into(),
            )),
            border: round(2.0),
            ..Default::default()
        });

    let bar_row: Element<'a, Message> = if empty_portion > 0 {
        row![
            bar_fill,
            Space::new().width(Length::FillPortion(empty_portion))
        ]
        .width(Length::Fill)
        .into()
    } else {
        bar_fill.into()
    };

    let track = container(bar_row)
        .width(Length::Fill)
        .height(4.0)
        .style(|_| rounded(Color::from_rgba(1.0, 1.0, 1.0, 0.08), 2.0));

    let label_line = row![
        container(
            elide(game.name.as_str())
                .size(13)
                .font(if index == 0 { BOLD } else { SEMIBOLD })
                .color(INK_PRIMARY)
        )
        .width(Length::Fill),
        text(format_commas(game.sessions))
            .size(12)
            .font(BOLD)
            .color(if index == 0 {
                ACCENT_GOLD
            } else {
                INK_SECONDARY
            }),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let details = column![label_line, track].spacing(4).width(Length::Fill);

    row![rank, icon, details]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

fn top_emojis_panel<'a>(cx: Ctx<'a>, data: &'a CheckpointData) -> Element<'a, Message> {
    let header = row![
        cx.look.glyph(Icon::Smile, 13, ACCENT_AMBER),
        text("TOP EMOJIS").size(11).font(BOLD).color(INK_MUTED),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut strip = row![].spacing(8).align_y(Alignment::Center);
    if data.top_emojis.is_empty() {
        strip = strip.push(text("No emojis recorded.").size(12).color(INK_MUTED));
    } else {
        for emoji in data.top_emojis.iter().take(5) {
            strip = strip.push(emoji_chip(cx, emoji));
        }
    }

    panel_box(column![header, strip].spacing(8).into())
}

fn emoji_chip<'a>(cx: Ctx<'a>, emoji: &'a CheckpointEmoji) -> Element<'a, Message> {
    let face: Element<'a, Message> = if let Some(picture) = emoji
        .picture
        .as_deref()
        .and_then(|url| cx.picture(url, 26, 26, false))
    {
        Pic::square(picture, 26.0).into()
    } else if let Some(picture) =
        yapfast_core::emoji::unicode_glyph(&emoji.name).and_then(|key| cx.emoji_picture(key, 26))
    {
        Pic::square(picture, 26.0).into()
    } else {
        text(emoji.name.as_str()).size(18).color(INK_PRIMARY).into()
    };

    let caption = if emoji.id.is_some() {
        emoji.name.clone()
    } else {
        let code = yapfast_core::emoji::shortcode(&emoji.name);
        let trimmed = code.trim_matches(':');
        if trimmed.is_empty() {
            emoji.name.clone()
        } else {
            trimmed.to_owned()
        }
    };

    container(
        column![
            face,
            elide(caption)
                .size(10)
                .font(MEDIUM)
                .color(INK_MUTED)
                .shrink(),
        ]
        .spacing(4)
        .align_x(Alignment::Center),
    )
    .padding([7, 6])
    .width(Length::FillPortion(1))
    .center_x(Length::FillPortion(1))
    .style(|_| container::Style {
        background: Some(CHIP_BG.into()),
        border: Border {
            color: PANEL_EDGE,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn top_servers_panel<'a>(cx: Ctx<'a>, data: &'a CheckpointData) -> Element<'a, Message> {
    let header = row![
        cx.look.glyph(Icon::Crown, 14, ACCENT_GOLD),
        text("TOP SERVERS").size(11).font(BOLD).color(INK_MUTED),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut body = column![header].spacing(10);

    let Some(first) = data.top_guilds.first() else {
        body = body.push(text("No top server recorded.").size(12).color(INK_MUTED));
        return panel_box(body.into());
    };

    body = body.push(featured_guild_row(cx, first));

    if data.top_guilds.len() > 1 {
        let mut runner_ups = row![].spacing(8).width(Length::Fill);
        for (offset, guild) in data.top_guilds.iter().skip(1).take(2).enumerate() {
            runner_ups = runner_ups.push(compact_guild_chip(cx, offset + 2, guild));
        }
        body = body.push(runner_ups);
    }

    panel_box(body.into())
}

fn featured_guild_row<'a>(cx: Ctx<'a>, guild: &'a CheckpointGuild) -> Element<'a, Message> {
    let icon: Element<'a, Message> = match guild
        .icon
        .as_deref()
        .and_then(|url| cx.picture(url, 44, 44, true))
    {
        Some(handle) => Pic::square(handle, 44.0).radius(12.0).into(),
        None => cx.avatar_tinted(None, &guild.name, &guild.id, 44.0, 12.0, 1.0),
    };

    let mut title_row = row![
        container(text("#1").size(10).font(BOLD).color(ACCENT_GOLD))
            .padding([2, 6])
            .style(|_| container::Style {
                background: Some(faded(ACCENT_GOLD, 0.16).into()),
                border: round(6.0),
                ..Default::default()
            }),
        container(
            elide(guild.name.as_str())
                .size(16)
                .font(BOLD)
                .color(INK_PRIMARY)
        )
        .width(Length::Fill),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if let Some(pct) = format_percentile(guild.days_percentile) {
        title_row = title_row.push(
            container(text(pct).size(10).font(BOLD).color(ACCENT_CYAN))
                .padding([2, 6])
                .style(|_| container::Style {
                    background: Some(faded(ACCENT_CYAN, 0.14).into()),
                    border: round(999.0),
                    ..Default::default()
                }),
        );
    }

    let mut parts = Vec::new();
    if let Some(days) = guild.days_interacted {
        parts.push(format!("{days}d active"));
    }
    if let Some(mins) = guild.voice_minutes
        && mins > 0.0
    {
        parts.push(format!("{} voice", format_hours(mins)));
    }
    if let Some(msgs) = guild.messages_sent {
        parts.push(format!("{} msgs", format_commas(msgs)));
    }
    let stats_line = parts.join(" · ");

    let mut info = column![title_row].spacing(4).width(Length::Fill);
    if !stats_line.is_empty() {
        info = info.push(elide(stats_line).size(11).font(MEDIUM).color(INK_SECONDARY));
    }

    container(row![icon, info].spacing(10).align_y(Alignment::Center))
        .padding([8, 10])
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(CHIP_BG.into()),
            border: Border {
                color: faded(ACCENT_GOLD, 0.25),
                width: 1.0,
                radius: 10.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn compact_guild_chip<'a>(
    cx: Ctx<'a>,
    rank: usize,
    guild: &'a CheckpointGuild,
) -> Element<'a, Message> {
    let icon: Element<'a, Message> = match guild
        .icon
        .as_deref()
        .and_then(|url| cx.picture(url, 22, 22, true))
    {
        Some(handle) => Pic::square(handle, 22.0).radius(6.0).into(),
        None => cx.avatar_tinted(None, &guild.name, &guild.id, 22.0, 6.0, 1.0),
    };

    let rank_color = if rank == 2 {
        ACCENT_SILVER
    } else {
        ACCENT_BRONZE
    };
    container(
        row![
            text(format!("#{rank}"))
                .size(10)
                .font(BOLD)
                .color(rank_color),
            icon,
            elide(guild.name.as_str())
                .size(12)
                .font(SEMIBOLD)
                .color(INK_PRIMARY),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([6, 8])
    .width(Length::FillPortion(1))
    .style(|_| container::Style {
        background: Some(CHIP_BG.into()),
        border: Border {
            color: PANEL_EDGE,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn sidekick_panel<'a>(cx: Ctx<'a>, data: &'a CheckpointData) -> Element<'a, Message> {
    let header = row![
        cx.look.glyph(Icon::Users, 14, ACCENT_CYAN),
        text("SIDEKICK & SQUAD")
            .size(11)
            .font(BOLD)
            .color(INK_MUTED),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut body = column![header].spacing(10);

    if let Some(sidekick) = &data.sidekick {
        let user = &sidekick.user;
        let avatar = cx.face(
            Face::new(Some(user.avatar.as_str()), &user.name, 42.0)
                .ring(Some((GOLD_RGB, 2.0, 1.5))),
        );

        let mut name_line = row![
            elide(user.name.as_str())
                .size(15)
                .font(BOLD)
                .color(INK_PRIMARY),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if let Some(tag) = &user.tag {
            name_line = name_line.push(
                container(text(tag.as_str()).size(10).font(BOLD).color(INK_SECONDARY))
                    .padding([1, 5])
                    .style(|_| container::Style {
                        background: Some(Color::from_rgba(1.0, 1.0, 1.0, 0.08).into()),
                        border: round(5.0),
                        ..Default::default()
                    }),
            );
        }

        let shared = format!(
            "{} voice · {} msgs",
            format_hours(sidekick.voice_minutes),
            format_commas(sidekick.messages_sent)
        );
        let mut info = column![name_line].spacing(2).width(Length::Fill);
        if !user.username.is_empty() {
            info = info.push(
                elide(format!("@{}", user.username))
                    .size(11)
                    .color(INK_MUTED),
            );
        }
        info = info.push(elide(shared).size(11).font(SEMIBOLD).color(ACCENT_CYAN));

        body = body.push(
            container(row![avatar, info].spacing(10).align_y(Alignment::Center))
                .padding([8, 10])
                .width(Length::Fill)
                .style(|_| container::Style {
                    background: Some(CHIP_BG.into()),
                    border: Border {
                        color: faded(ACCENT_CYAN, 0.25),
                        width: 1.0,
                        radius: 10.0.into(),
                    },
                    ..Default::default()
                }),
        );
    } else {
        body = body.push(text("No sidekick recorded.").size(12).color(INK_MUTED));
    }

    if !data.top_users.is_empty() {
        let mut squad_row = row![].spacing(8).width(Length::Fill);
        for friend in data.top_users.iter().take(3) {
            squad_row = squad_row.push(squad_chip(cx, friend));
        }
        body = body.push(squad_row);
    }

    panel_box(body.into())
}

fn squad_chip<'a>(cx: Ctx<'a>, friend: &'a CheckpointFriend) -> Element<'a, Message> {
    let avatar = cx.face(Face::new(Some(friend.avatar.as_str()), &friend.name, 24.0));
    container(
        row![
            avatar,
            elide(friend.name.as_str())
                .size(12)
                .font(SEMIBOLD)
                .color(INK_PRIMARY),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([5, 8])
    .width(Length::FillPortion(1))
    .style(|_| container::Style {
        background: Some(CHIP_BG.into()),
        border: Border {
            color: PANEL_EDGE,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn poster_footer<'a>(cx: Ctx<'a>, data: &'a CheckpointData, claimed: bool) -> Element<'a, Message> {
    let right: Element<'a, Message> = if claimed {
        let label = match data.character_name.as_deref() {
            Some(name) => format!("Decoration Claimed · {name}"),
            None => "Checkpoint Decoration Claimed".to_owned(),
        };
        row![
            cx.look.glyph(Icon::Check, 12, ACCENT_EMERALD),
            text(label).size(11).font(SEMIBOLD).color(ACCENT_EMERALD),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    } else {
        text("discord.com/checkpoint")
            .size(11)
            .font(MEDIUM)
            .color(Color::from_rgba(1.0, 1.0, 1.0, 0.34))
            .into()
    };

    row![
        text("Discord Rust · Checkpoint")
            .size(11)
            .font(MEDIUM)
            .color(Color::from_rgba(1.0, 1.0, 1.0, 0.34))
            .width(Length::Fill),
        right,
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn panel_box<'a>(child: Element<'a, Message>) -> Element<'a, Message> {
    container(child)
        .padding([12, 14])
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(PANEL_BG.into()),
            border: Border {
                color: PANEL_EDGE,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn loading_card<'a>(cx: Ctx<'a>) -> Element<'a, Message> {
    container(
        column![
            cx.look.glyph(Icon::Trophy, 32, ACCENT_GOLD),
            text("Loading Discord Checkpoint...")
                .size(16)
                .font(BOLD)
                .color(INK_PRIMARY),
            text("Fetching your recap stats from Discord")
                .size(13)
                .color(INK_MUTED),
        ]
        .spacing(8)
        .align_x(Alignment::Center),
    )
    .padding([48, 24])
    .center_x(Length::Fill)
    .into()
}

fn error_card<'a>(cx: Ctx<'a>, error: &'a str) -> Element<'a, Message> {
    container(
        column![
            cx.look.glyph(Icon::Trophy, 30, ACCENT_RED),
            text("Could not load Checkpoint")
                .size(16)
                .font(BOLD)
                .color(INK_PRIMARY),
            text(error).size(13).color(INK_SECONDARY),
        ]
        .spacing(8)
        .align_x(Alignment::Center),
    )
    .padding([40, 24])
    .center_x(Length::Fill)
    .into()
}

fn unavailable_card<'a>(cx: Ctx<'a>, availability: &'a str) -> Element<'a, Message> {
    let detail = if availability.is_empty() {
        "Discord didn't return recap stats for this account yet.".to_owned()
    } else {
        format!("Discord reported availability: \"{availability}\".")
    };
    container(
        column![
            cx.look.glyph(Icon::Trophy, 30, ACCENT_GOLD),
            text("Discord Checkpoint Unavailable")
                .size(16)
                .font(BOLD)
                .color(INK_PRIMARY),
            text(detail).size(13).color(INK_SECONDARY),
        ]
        .spacing(8)
        .align_x(Alignment::Center),
    )
    .padding([40, 24])
    .center_x(Length::Fill)
    .into()
}

/// Action bar cleanly separated OUTSIDE and BELOW the framed poster card.
fn action_bar<'a>(checkpoint: &'a Checkpoint, cx: Ctx<'a>, width: f32) -> Element<'a, Message> {
    let cp_state = &cx.state.checkpoint;
    let has_stats = cp_state
        .data
        .as_deref()
        .is_some_and(CheckpointData::has_stats);
    let can_claim = has_stats
        && !cp_state.claimed
        && cp_state
            .data
            .as_deref()
            .is_some_and(|data| !data.has_character);

    let mut actions = row![].spacing(8).align_y(Alignment::Center);

    if has_stats {
        actions = actions
            .push(pill_button(
                cx,
                Icon::Copy,
                if checkpoint.capturing {
                    "Capturing..."
                } else {
                    "Copy Image"
                },
                ACCENT_BLURPLE,
                INK_PRIMARY,
                (!checkpoint.capturing)
                    .then_some(Message::Checkpoint(Event::Capture(CaptureTarget::Copy))),
            ))
            .push(pill_button(
                cx,
                Icon::Download,
                "Save PNG",
                PANEL_BG,
                INK_PRIMARY,
                (!checkpoint.capturing)
                    .then_some(Message::Checkpoint(Event::Capture(CaptureTarget::Save))),
            ));
    }

    if can_claim {
        actions = actions.push(pill_button(
            cx,
            Icon::Sparkles,
            if cp_state.claiming {
                "Claiming..."
            } else {
                "Claim Decoration"
            },
            faded(ACCENT_GOLD, 0.20),
            ACCENT_GOLD,
            (!cp_state.claiming).then_some(Message::Checkpoint(Event::ClaimLoot)),
        ));
    }

    actions = actions
        .push(pill_button(
            cx,
            Icon::Refresh,
            if cp_state.loading {
                "Loading..."
            } else {
                "Refresh"
            },
            PANEL_BG,
            INK_SECONDARY,
            (!cp_state.loading).then_some(Message::Checkpoint(Event::Refresh)),
        ))
        .push(pill_button(
            cx,
            Icon::X,
            "Close",
            PANEL_BG,
            INK_SECONDARY,
            Some(Message::Checkpoint(Event::Close)),
        ));

    container(actions)
        .padding([6, 10])
        .max_width(width)
        .style(|_| container::Style {
            background: Some(Color::from_rgba(0.06, 0.07, 0.13, 0.92).into()),
            border: Border {
                color: PANEL_EDGE,
                width: 1.0,
                radius: 12.0.into(),
            },
            shadow: card_shadow(),
            ..Default::default()
        })
        .into()
}

fn pill_button<'a>(
    cx: Ctx<'a>,
    icon: Icon,
    label: &'a str,
    bg: Color,
    fg: Color,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let hover = Color {
        r: (bg.r + 0.08).min(1.0),
        g: (bg.g + 0.08).min(1.0),
        b: (bg.b + 0.08).min(1.0),
        a: (bg.a + 0.12).min(1.0),
    };
    let mut btn = button(
        row![
            cx.look.glyph(icon, 14, fg),
            text(label).size(12).font(SEMIBOLD).color(fg),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([7, 12]))
    .style(lit_style(Some(bg), hover, 8.0));
    if let Some(message) = on_press {
        btn = btn.on_press(message);
    }
    btn.into()
}

/// Records the drawn bounds of the framed poster card without affecting layout.
struct Placed<'a>(&'a Cell<Rectangle>);

impl Hooks<Message> for Placed<'_> {
    type State = Stateless;

    fn draw(
        &self,
        _: &Stateless,
        renderer: &mut iced::Renderer,
        at: At,
        child: &mut dyn FnMut(&mut iced::Renderer),
    ) {
        self.0.set(at.bounds);
        child(renderer);
    }
}

/// Crops `shot` tightly to `spot` (in logical root-frame coordinates) and encodes PNG bytes.
pub(crate) fn crop_card_png(
    shot: &window::Screenshot,
    spot: Rectangle,
    frame: iced::Size,
) -> Result<Vec<u8>, String> {
    let width = shot.size.width;
    let height = shot.size.height;
    let expected = width as usize * height as usize * 4;
    if width == 0 || height == 0 || shot.rgba.len() != expected {
        return Err("Captured screenshot frame was empty.".into());
    }

    let (x0, y0, crop_w, crop_h) = if spot.width > 0.0 && spot.height > 0.0 {
        let sx = if frame.width > 0.0 {
            width as f32 / frame.width
        } else {
            shot.scale_factor
        };
        let sy = if frame.height > 0.0 {
            height as f32 / frame.height
        } else {
            shot.scale_factor
        };
        let x0 = ((spot.x * sx).floor().max(0.0) as u32).min(width.saturating_sub(1));
        let y0 = ((spot.y * sy).floor().max(0.0) as u32).min(height.saturating_sub(1));
        let x1 = (((spot.x + spot.width) * sx).ceil().max(0.0) as u32).clamp(x0 + 1, width);
        let y1 = (((spot.y + spot.height) * sy).ceil().max(0.0) as u32).clamp(y0 + 1, height);
        (x0, y0, x1 - x0, y1 - y0)
    } else {
        (0, 0, width, height)
    };

    let mut cropped = Vec::with_capacity(crop_w as usize * crop_h as usize * 4);
    let stride = width as usize * 4;
    let row_start = x0 as usize * 4;
    let row_len = crop_w as usize * 4;
    for y in y0..(y0 + crop_h) {
        let offset = y as usize * stride + row_start;
        cropped.extend_from_slice(&shot.rgba[offset..offset + row_len]);
    }

    let image = image::RgbaImage::from_raw(crop_w, crop_h, cropped)
        .ok_or_else(|| "Could not build screenshot image buffer.".to_owned())?;
    let mut out = Cursor::new(Vec::new());
    image
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|error| format!("Could not encode PNG: {error}"))?;
    Ok(out.into_inner())
}

fn suggested_filename(username: &str) -> String {
    let clean: String = username
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '-')
        .collect();
    if clean.is_empty() {
        "discord-checkpoint.png".to_owned()
    } else {
        format!("discord-checkpoint-{clean}.png")
    }
}

fn format_commas(value: u64) -> String {
    let raw = value.to_string();
    let mut out = String::with_capacity(raw.len() + raw.len() / 3);
    for (idx, ch) in raw.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn format_hours(minutes: f64) -> String {
    if minutes < 60.0 {
        return format!("{}m", minutes.round().max(0.0) as u64);
    }
    let hours = minutes / 60.0;
    if hours >= 1000.0 {
        format!("{}h", format_commas(hours.round() as u64))
    } else {
        format!("{hours:.1}h")
    }
}

fn format_percentile(percentile: Option<f64>) -> Option<String> {
    let p = percentile?;
    if !p.is_finite() || p <= 0.0 || p >= 100.0 {
        return None;
    }
    let top = (100.0 - p).max(0.1);
    if top < 10.0 {
        Some(format!("Top {top:.1}%"))
    } else {
        Some(format!("Top {:.0}%", top.round()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_checkpoint_numbers_and_percentiles() {
        assert_eq!(format_commas(0), "0");
        assert_eq!(format_commas(420), "420");
        assert_eq!(format_commas(12_345), "12,345");
        assert_eq!(format_commas(1_234_567), "1,234,567");

        assert_eq!(format_hours(45.2), "45m");
        assert_eq!(format_hours(6_030.0), "100.5h");
        assert_eq!(format_hours(1_800.0), "30.0h");
        assert_eq!(format_hours(72_000.0), "1,200h");

        assert_eq!(format_percentile(Some(92.5)).as_deref(), Some("Top 7.5%"));
        assert_eq!(format_percentile(Some(90.1)).as_deref(), Some("Top 9.9%"));
        assert_eq!(format_percentile(Some(75.0)).as_deref(), Some("Top 25%"));
        assert_eq!(format_percentile(None), None);
    }

    #[test]
    fn crops_screenshot_to_poster_card_bounds_and_encodes_png() {
        // 4x4 image at 2x scale (2x2 logical frame): top-left red, bottom-right green.
        let mut rgba = vec![0u8; 4 * 4 * 4];
        for y in 0..4u32 {
            for x in 0..4u32 {
                let offset = (y as usize * 4 + x as usize) * 4;
                if x >= 2 && y >= 2 {
                    rgba[offset..offset + 4].copy_from_slice(&[0, 255, 0, 255]);
                } else {
                    rgba[offset..offset + 4].copy_from_slice(&[255, 0, 0, 255]);
                }
            }
        }
        let shot = window::Screenshot::new(rgba, iced::Size::new(4, 4), 2.0);
        // Logical card occupies (1, 1) -> 1x1 inside 2x2 frame => physical (2..4, 2..4).
        let png = crop_card_png(
            &shot,
            Rectangle::new(iced::Point::new(1.0, 1.0), iced::Size::new(1.0, 1.0)),
            iced::Size::new(2.0, 2.0),
        )
        .expect("crop succeeds");
        let decoded = image::load_from_memory(&png).expect("valid png").to_rgba8();
        assert_eq!(decoded.dimensions(), (2, 2));
        for pixel in decoded.pixels() {
            assert_eq!(pixel.0, [0, 255, 0, 255]);
        }
    }

    #[test]
    fn title_bar_opens_checkpoint_collects_pictures_and_escape_closes() {
        use yapfast_core::chat::{CheckpointSidekick, Event as CoreEvent};

        let (mut app, _folder) = crate::tests::preview();
        assert!(!app.checkpoint.open);

        let _ = app.update(Message::Bar(crate::window_bar::Event::Checkpoint));
        assert!(app.checkpoint.open);

        let sample = CheckpointData {
            availability: "full".into(),
            has_character: false,
            character_name: None,
            power_level: 12345.67,
            power_percentile: Some(92.5),
            voice_minutes: 6000.0,
            voice_percentile: Some(88.4),
            messages_sent: 420,
            messages_percentile: Some(75.0),
            emojis_sent: 35,
            emojis_percentile: Some(61.2),
            total_days_played: 48,
            total_days_played_percentile: Some(64.0),
            total_games_played: 5,
            total_games_played_percentile: Some(55.5),
            top_games: vec![CheckpointGame {
                id: "700136079562375258".into(),
                name: "VALORANT".into(),
                sessions: 84,
                icon: Some("https://cdn.discordapp.com/app-icons/1/abc.png".into()),
                cover: None,
            }],
            top_guilds: vec![CheckpointGuild {
                id: "200000000000000002".into(),
                name: "Example Guild".into(),
                icon: Some("https://cdn.discordapp.com/icons/2/def.png".into()),
                days_interacted: Some(72),
                days_percentile: Some(85.0),
                messages_sent: Some(250),
                voice_minutes: Some(3200.0),
            }],
            top_emojis: vec![
                CheckpointEmoji {
                    name: "👍".into(),
                    id: None,
                    animated: false,
                    picture: None,
                },
                CheckpointEmoji {
                    name: "party_cat".into(),
                    id: Some("100000000000000001".into()),
                    animated: true,
                    picture: Some(
                        "https://cdn.discordapp.com/emojis/100000000000000001.png".into(),
                    ),
                },
            ],
            sidekick: Some(CheckpointSidekick {
                user: CheckpointFriend {
                    id: "300000000000000003".into(),
                    name: "Alex".into(),
                    username: "alex".into(),
                    avatar: "https://cdn.discordapp.com/avatars/3/ghi.png".into(),
                    tag: Some("TAG".into()),
                },
                messages_sent: 14,
                voice_minutes: 1800.0,
            }),
            top_users: vec![CheckpointFriend {
                id: "400000000000000004".into(),
                name: "Sam".into(),
                username: "sam".into(),
                avatar: "https://cdn.discordapp.com/avatars/4/jkl.png".into(),
                tag: None,
            }],
        };

        let _ = app
            .client
            .app
            .apply(CoreEvent::CheckpointLoaded(Ok(sample)));
        let _ = app.sync();

        let urls = pictures(&app);
        assert!(urls.iter().any(|u| u.contains("/app-icons/1/abc.png")));
        assert!(urls.iter().any(|u| u.contains("/icons/2/def.png")));
        assert!(
            urls.iter()
                .any(|u| u.contains("/emojis/100000000000000001.png"))
        );
        assert!(urls.iter().any(|u| u.contains("/avatars/3/ghi.png")));
        assert!(urls.iter().any(|u| u.contains("/avatars/4/jkl.png")));

        // Verify the view builds cleanly without panicking.
        {
            let mut ui = iced_test::Simulator::with_size(
                iced::Settings::default(),
                iced::Size::new(1280.0, 800.0),
                app.view(),
            );
            assert!(ui.find("POWER LEVEL").is_ok());
            assert!(ui.find("VALORANT").is_ok());
            assert!(ui.find("Copy Image").is_ok());
            assert!(ui.find("Claim Decoration").is_ok());
        }

        // Escape closes the modal cleanly.
        let _ = app.update(Message::Key(
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            iced::keyboard::Modifiers::empty(),
        ));
        assert!(!app.checkpoint.open);
        assert!(pictures(&app).is_empty());
    }
}
