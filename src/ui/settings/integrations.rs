use std::{cell::Cell, rc::Rc};

use super::{Navigation, Page, description, note, page, section, setting};
use crate::{
    app::SETTINGS,
    fmt,
    i18n::{Key, keys as S, tr},
    settings::CustomIntegration,
    ui::{controls::*, element::*, text::Symbol, theme::Res},
    util::{self, file_dialog},
};

/// Label above a field
pub(super) fn caption(key: Key) -> El {
    text(tr(key)).foreground(Res::TextFillColorSecondary).el().clone()
}

/// Two buttons of the same width below a list
pub(super) fn list_buttons(new: &El, delete: &El) -> El {
    grid(&[STAR, STAR], &[])
        .margin((0, 8, 4, 0))
        .row(1)
        .child(new.clone().horizontal(Place::Stretch).margin((0, 0, 4, 0)))
        .child(delete.clone().horizontal(Place::Stretch).margin((4, 0, 0, 0)).column(1))
}

fn names() -> Vec<String> {
    SETTINGS.with(|s| s.custom_integrations.iter().map(|i| i.name.clone()).collect())
}

/// The programs that are started together with Roblox
fn custom_integrations() -> El {
    let selected = Rc::new(Cell::new(None));
    let list = list_box();
    let (name, location) = (text_box(""), text_box("").placeholder("C:\\Windows\\System32\\cmd.exe"));
    let arguments = multiline_text_box("")
        .placeholder(crate::i18n::format("/k echo {0}", &[&tr(S::Menu_Integrations_Custom_LaunchArgs_Placeholder)]))
        .accepts_tab();
    let auto_close = check_box(tr(S::Menu_Integrations_Custom_AutoClose), true);
    let new = icon_button(Symbol::ADD28, tr(S::Common_New));
    let delete = button_styled(Some(Symbol::DELETE28), tr(S::Common_Delete), Appearance::Danger);
    let browse = icon_button(Symbol::FOLDER24, tr(S::Common_Browse)).height(34);

    let place = grid(&[STAR, AUTO], &[])
        .margin((0, 4, 0, 0))
        .child(&location)
        .child(browse.clone().margin((8, 0, 0, 0)).column(1));
    let details = stack()
        .margin((4, 0, 0, 0))
        .row_span(2)
        .column(1)
        .child(caption(S::Common_Name))
        .child((&name).margin((0, 4, 0, 0)))
        .child(caption(S::Menu_Integrations_Custom_AppLocation).margin((0, 8, 0, 0)))
        .child(place)
        .child(caption(S::Menu_Integrations_Custom_LaunchArgs).margin((0, 8, 0, 0)))
        .child((&arguments).margin((0, 4, 0, 0)))
        .child((&auto_close).margin((0, 8, 0, 0)));
    let nothing = text(tr(S::Menu_Integrations_Custom_NoneSelected)).wrap().centered().row_span(2).column(1);

    // shows the selected one, or that there is none
    let show: Rc<dyn Fn(Option<usize>)> = {
        let (selected, details, nothing, delete) = (selected.clone(), details.clone(), nothing.el().clone(), delete.clone());
        let (name, location, arguments, auto_close) = (name.clone(), location.clone(), arguments.clone(), auto_close.clone());
        Rc::new(move |index| {
            let chosen = index.and_then(|i| SETTINGS.with(|s| s.custom_integrations.get(i).cloned()));
            selected.set(index.filter(|_| chosen.is_some()));
            let visibility = |on| if on { Visibility::Visible } else { Visibility::Hidden };
            details.set_visibility(visibility(chosen.is_some()));
            nothing.set_visibility(visibility(chosen.is_none()));
            delete.set_enabled(chosen.is_some());
            if let Some(chosen) = chosen {
                name.set_text(&chosen.name);
                location.set_text(&chosen.location);
                arguments.set_text(&chosen.launch_args);
                auto_close.set_checked(chosen.auto_close);
            }
        })
    };
    let select = {
        let (list, show) = (list.clone(), show.clone());
        move |index: Option<usize>| {
            list.set_items(&names(), index);
            show(index);
        }
    };
    select((!names().is_empty()).then_some(0));
    let _ = list.clone().changed(move |index| show(index));

    let change = {
        let selected = selected.clone();
        move |change: &dyn Fn(&mut CustomIntegration)| {
            if let Some(index) = selected.get() {
                SETTINGS.update(|s| s.custom_integrations.get_mut(index).map(change));
            }
        }
    };
    let (edit, shown, at) = (change.clone(), list.clone(), selected.clone());
    let _ = name.changed(move |new| {
        edit(&|i| i.name = new.to_owned());
        shown.set_items(&names(), at.get());
    });
    let edit = change.clone();
    let _ = location.changed(move |new| edit(&|i| i.location = new.to_owned()));
    let edit = change.clone();
    let _ = arguments.changed(move |new| edit(&|i| i.launch_args = new.to_owned()));
    let edit = change.clone();
    let _ = auto_close.changed(move |on| edit(&|i| i.auto_close = on));

    let show_new = select.clone();
    new.on_click(move || {
        let name = tr(S::Menu_Integrations_Custom_NewIntegration);
        let last = SETTINGS.update(|s| {
            s.custom_integrations.push(CustomIntegration { name, ..Default::default() });
            s.custom_integrations.len() - 1
        });
        show_new(Some(last));
    });
    let (show_last, at) = (select.clone(), selected.clone());
    delete.on_click(move || {
        let Some(index) = at.get() else { return };
        let left = SETTINGS.update(|s| {
            s.custom_integrations.remove(index);
            s.custom_integrations.len()
        });
        show_last(left.checked_sub(1));
    });
    browse.on_click(move || {
        if let Some(file) = file_dialog::open_file(&tr(S::Menu_AllFiles), "*.*") {
            change(&|i| {
                i.name = util::file_name(&file);
                i.location = file.to_string_lossy().into_owned();
            });
            select(selected.get());
        }
    });

    grid(&[Track::Px(250.0), STAR], &[STAR, AUTO])
        .margin((0, 8, 0, 0))
        .child((&list).margin((0, 0, 4, 0)))
        .child(list_buttons(&new, &delete))
        .child(details)
        .child(nothing)
}

pub fn create(_: &Rc<Navigation>) -> Page {
    let tracking = setting(|s| s.enable_activity_tracking, |s, on| s.enable_activity_tracking = on);
    let location = setting(|s| s.show_server_details, |s, on| s.show_server_details = on);
    let desktop_app = setting(|s| s.use_disable_app_patch, |s, on| s.use_disable_app_patch = on);
    let discord = setting(|s| s.use_discord_rich_presence, |s, on| s.use_discord_rich_presence = on);
    let joining = setting(|s| !s.hide_rpc_buttons, |s, on| s.hide_rpc_buttons = !on);
    let account = setting(|s| s.show_account_on_rich_presence, |s, on| s.show_account_on_rich_presence = on);

    let card = |title: Key, description: String, help: Option<&'static str>, control: &Switch| {
        option(tr(title), Some(&description), help, control)
    };
    let tracking_card = card(
        S::Menu_Integrations_EnableActivityTracking_Title,
        tr(S::Menu_Integrations_EnableActivityTracking_Description),
        Some("https://corestrap.app/wiki/features/activity-tracking/"),
        &tracking,
    );
    let location_card = card(
        S::Menu_Integrations_QueryServerLocation_Title,
        fmt!(S::Menu_Integrations_QueryServerLocation_Description, "https://ipinfo.io"),
        Some("https://corestrap.app/wiki/features/server-location-hints/"),
        &location,
    );
    const DESKTOP_APP_HELP: &str = "https://corestrap.app/wiki/features/dont-exit-to-desktop-app/";
    let desktop_app_card = card(
        S::Menu_Integrations_DesktopApp_Title,
        fmt!(S::Menu_Integrations_DesktopApp_Description, DESKTOP_APP_HELP),
        Some(DESKTOP_APP_HELP),
        &desktop_app,
    );
    let discord_card = card(
        S::Menu_Integrations_ShowGameActivity_Title,
        fmt!(S::Menu_Integrations_ShowGameActivity_Description, "https://corestrap.app/wiki/help/discord-rich-presence-not-working/"),
        None,
        &discord,
    );
    let joining_card =
        card(S::Menu_Integrations_AllowActivityJoining_Title, tr(S::Menu_Integrations_AllowActivityJoining_Description), None, &joining);
    let account_card =
        card(S::Menu_Integrations_ShowAccountOnProfile_Title, tr(S::Menu_Integrations_ShowAccountOnProfile_Description), None, &account);

    // what needs something else is turned off together with it
    let refresh = {
        let tracked = [location_card.clone(), desktop_app_card.clone(), discord_card.clone()];
        let with_discord = [joining_card.clone(), account_card.clone()];
        let discord = discord.clone();
        move || {
            let s = SETTINGS.get();
            tracked.iter().for_each(|c| c.set_enabled(s.enable_activity_tracking));
            with_discord.iter().for_each(|c| c.set_enabled(s.use_discord_rich_presence));
            location.set_checked(s.show_server_details);
            desktop_app.set_checked(s.use_disable_app_patch);
            discord.set_checked(s.use_discord_rich_presence);
            joining.set_checked(!s.hide_rpc_buttons);
            account.set_checked(s.show_account_on_rich_presence);
        }
    };
    refresh();
    let update = refresh.clone();
    let _ = discord.changed(move |on| {
        if !on {
            SETTINGS.update(|s| (s.hide_rpc_buttons, s.show_account_on_rich_presence) = (true, false));
        }
        update();
    });
    let _ = tracking.changed(move |on| {
        if !on {
            SETTINGS.update(|s| {
                (s.show_server_details, s.use_disable_app_patch, s.use_discord_rich_presence) = (false, false, false);
                (s.hide_rpc_buttons, s.show_account_on_rich_presence) = (true, false);
            });
        }
        refresh();
    });

    let discord_note = fmt!(S::Menu_Integrations_RequiresActivityTracking, "https://corestrap.app/wiki/features/discord-rich-presence/");
    page(
        stack()
            .child(description(S::Menu_Integrations_Description))
            .child(section(S::Menu_Integrations_ActivityTracking))
            .child(tracking_card)
            .child(location_card)
            .child(desktop_app_card)
            .child(section(S::Common_DiscordRichPresence))
            .child(note(&discord_note))
            .child(discord_card)
            .child(joining_card)
            .child(account_card)
            .child(section(S::Menu_Integrations_Custom_Title))
            .child(note(&tr(S::Menu_Integrations_Custom_Description)))
            .child(custom_integrations()),
    )
    .into()
}
