use std::rc::Rc;

use super::{Navigation, Page, description, page};
use crate::{
    app::{self, PROJECT_NAME},
    fmt,
    i18n::{Key, keys as S, tr},
    paths,
    tasks::{ExtractIconsTask, ShortcutTask},
    ui::{controls::*, element::*, theme::Res},
};

fn shortcut(title: Key, task: Rc<ShortcutTask>) -> El {
    option(tr(title), None, None, switch(task.state()).changed(move |on| task.set_state(on)))
}

pub fn create(_: &Rc<Navigation>) -> Page {
    let icons = ExtractIconsTask::new();
    let icons = switch(icons.state()).changed(move |on| icons.set_state(on));
    let explanation = |key| text(tr(key)).wrap().foreground(Res::TextFillColorSecondary);

    let general = grid(&[STAR, STAR], &[])
        .child(
            shortcut(S::Common_Shortcuts_Desktop, ShortcutTask::new("Desktop", paths::desktop(), PROJECT_NAME, ""))
                .margin((0, 8, 4, 0)),
        )
        .child(
            shortcut(S::Common_Shortcuts_StartMenu, ShortcutTask::new("StartMenu", paths::windows_start_menu(), PROJECT_NAME, ""))
                .margin((4, 8, 0, 0))
                .column(1),
        );

    let on_desktop = |title: Key, name: &str, arguments| shortcut(title, ShortcutTask::new(name, paths::desktop(), &tr(title), arguments));
    let has_studio = app::is_studio_installed();
    let functions = grid(&[STAR, if has_studio { STAR } else { Track::Px(0.0) }, STAR], &[])
        .child(on_desktop(S::LaunchMenu_LaunchRoblox, "RobloxPlayer", "-player").margin((0, 8, 2, 0)))
        .child(
            on_desktop(S::LaunchMenu_LaunchRobloxStudio, "RobloxStudio", "-studio")
                .margin((2, 8, 2, 0))
                .column(1)
                .visible(has_studio),
        )
        .child(on_desktop(S::Menu_Title, "Settings", "-settings").margin((2, 8, 0, 0)).column(2));

    let icons_text = fmt!(S::Menu_Shortcuts_ExtractIcons_Description, "https://corestrap.app/wiki/info/using-roblox-icons-for-shortcuts/");
    page(
        stack()
            .child(description(S::Menu_Shortcuts_Description).margin((0, 0, 0, 16)))
            .child(option(tr(S::Menu_Shortcuts_ExtractIcons_Title), Some(&icons_text), None, icons).margin((0, 0, 0, 16)))
            .child(heading(tr(S::Menu_Shortcuts_General_Title)))
            .child(explanation(S::Menu_Shortcuts_General_Description))
            .child(general)
            .child(heading(tr(S::Menu_Shortcuts_Function_Title)).margin((0, 16, 0, 0)))
            .child(explanation(S::Menu_Shortcuts_Function_Description))
            .child(functions),
    )
    .into()
}
