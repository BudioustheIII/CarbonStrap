use std::{cell::Cell, sync::Arc};

use super::*;
use crate::{
    activity::{Activity, ActivityEvent, ActivityWatcher},
    enums::ServerType,
    error::Result,
    http,
    i18n::{keys as S, tr},
    logger,
    roblox_api::UniverseDetails,
    ui::{
        gfx::{Brush, ImageBrush, Stretch, Tile},
        platform,
        text::{MEDIUM, Symbol},
        theme::Color,
    },
};

/// The games to list, with their pictures
fn load(watcher: &ActivityWatcher) -> Result<Vec<(Activity, Option<Vec<u8>>)>> {
    let history = watcher.history();

    let mut missing: Vec<i64> = history.iter().map(|a| a.get()).filter(|a| a.universe_details.is_none()).map(|a| a.universe_id).collect();
    missing.sort_unstable();
    missing.dedup();
    if !missing.is_empty() {
        UniverseDetails::fetch(&missing)?;
        for entry in &history {
            entry.update(|a| {
                if a.universe_details.is_none() {
                    a.universe_details = UniverseDetails::load_from_cache(a.universe_id);
                }
            });
        }
    }

    // teleports within a game are shown as one visit
    let mut shown = Vec::new();
    for entry in &history {
        let data = entry.get();
        let Some(root) = &data.root else {
            shown.push(entry.clone());
            continue;
        };
        root.update(|r| {
            if r.time_left.zip(data.time_left).is_some_and(|(a, b)| a < b) {
                r.time_left = data.time_left;
            }
            if data.server_type == ServerType::Public {
                r.job_id = data.job_id.clone();
            }
        });
    }

    Ok(shown
        .into_iter()
        .map(|entry| {
            let url = entry.with(|a| a.universe_details.as_ref().and_then(|u| u.thumbnail.image_url.clone()));
            let picture = url.and_then(|u| http::get_bytes(&u).ok());
            (entry, picture)
        })
        .collect())
}

fn entry_card(entry: &Activity, picture: Option<Vec<u8>>, window: &Rc<Window>) -> El {
    let data = entry.get();
    let name = data.universe_details.as_ref().map(|u| u.data.name.clone()).unwrap_or_default();
    let background = picture.and_then(|p| Picture::load(&p).ok()).map(|image| {
        Brush::Image(Rc::new(ImageBrush {
            image,
            opacity: 1.0,
            stretch: Stretch::Fill,
            align: (0.5, 0.5),
            tile: Tile::None,
            viewbox: rect(0.0, 0.0, 1.0, 1.0),
            viewbox_relative: true,
            viewport: rect(0.0, 0.0, 1.0, 1.0),
            viewport_relative: true,
        }))
    });
    let rejoin = button_styled(Some(Symbol::PLAY28_FILLED), tr(S::ContextMenu_GameHistory_Rejoin), Appearance::Success);
    let entry = entry.clone();
    let rejoin = rejoin.foreground(Color::WHITE).horizontal(Place::Start).margin((0, 8, 0, 0)).clicked(on_window(window, move |w| {
        if let Err(e) = entry.rejoin_server() {
            logger::write_exception("ActivityData::RejoinServer", &e);
            crate::frontend::show_message_box(&e.message, Image::Error, crate::frontend::Buttons::Ok);
            return;
        }
        w.close();
    }));
    let content = grid(&[AUTO, STAR], &[])
        .child(border(background, None, 0, 0, 4).width(107).height(107))
        .child(
            stack()
                .column(1)
                .margin((16, 12, 12, 12))
                .vertical(Place::Center)
                .child(text(name).trim().font_size(18).weight(MEDIUM))
                .child(text(data.game_history_description()).trim().foreground(Res::TextFillColorSecondary))
                .child(rejoin),
        );
    border(Some(Res::ControlFillColorDefault.into()), Some(Brush::Elevation), 1, 0, 4).margin(4).child(content)
}

pub fn build(watcher: &Arc<ActivityWatcher>) -> Rc<Window> {
    let title = tr(S::ContextMenu_GameHistory_Title);
    let window = Window::new(Options {
        title: title.clone(),
        width: 580.0,
        height: 420.0,
        min: size(420.0, 420.0),
        resizable: true,
        icon: Picture::load(assets::APP_ICON).ok(),
        ..Default::default()
    });
    let (bar, _) = title_bar(&window, &title, TitleBarOptions { icon: true, ..Default::default() });
    let holder = panel().row(2);
    window.content.add(
        &grid(&[STAR], &[AUTO, AUTO, STAR])
            .child(bar)
            .child(text(tr(S::ContextMenu_GameHistory_Description)).wrap().margin((16, 8, 16, 0)).row(1))
            .child(holder.clone()),
    );

    let current = Rc::new(Cell::new(0));
    let (weak, source) = (Rc::downgrade(&window), watcher.clone());
    let reload = Rc::new(move || {
        let number = current.get() + 1;
        current.set(number);
        let ring = progress_ring();
        ring.set_indeterminate(true);
        holder.set_children([ring.el().clone().width(60).height(60).centered()]);
        let (holder, current, weak, source) = (holder.clone(), current.clone(), weak.clone(), source.clone());
        platform::run_async(
            move || load(&source),
            move |result| {
                // a newer request may already be running
                let Some(window) = weak.upgrade().filter(|_| current.get() == number) else { return };
                let content = match result {
                    Ok(entries) => {
                        let list = stack().margin(8);
                        for (entry, picture) in entries {
                            list.add(&entry_card(&entry, picture, &window));
                        }
                        scroll(list)
                    }
                    Err(e) => {
                        logger::write_exception("ServerHistoryViewModel::LoadData", &e);
                        text(e.message).wrap().margin((16, 8, 16, 0)).0
                    }
                };
                holder.set_children([content]);
            },
        );
    });
    reload();

    // handlers can be called from another thread, which must not touch what belongs to this one
    thread_local!(static RELOAD: std::cell::RefCell<Option<Rc<dyn Fn()>>> = const { std::cell::RefCell::new(None) });
    RELOAD.set(Some(reload));
    window.on_closed(|| RELOAD.set(None));
    static SUBSCRIBED: std::sync::Once = std::sync::Once::new();
    SUBSCRIBED.call_once(|| {
        watcher.subscribe(|event| {
            if matches!(event, ActivityEvent::GameLeave) {
                platform::post(|| {
                    let reload = RELOAD.with_borrow(|r| r.clone());
                    if let Some(reload) = reload {
                        reload();
                    }
                });
            }
        });
    });
    window
}
