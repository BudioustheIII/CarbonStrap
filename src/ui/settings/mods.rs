use std::{fs::File, io::Read, path::Path, rc::Rc};

use windows::{
    Win32::UI::Shell::{SHOP_FILEPATH, SHObjectProperties},
    core::{HSTRING, w},
};

use super::{Navigation, Page, action_text, choice, description, page, section, show_error};
use crate::{
    app_data::AppData,
    enums::{Choice, CursorType, EmojiType},
    fmt,
    i18n::{keys as S, tr},
    paths,
    tasks::{CursorTypeTask, EmojiFontTask, ModPresetTask, TextFontTask},
    ui::{controls::*, element::*, text::Symbol},
    util::{self, file_dialog},
};

/// Whether the file is a font, going by its name and how it starts
fn is_font(file: &Path) -> bool {
    const HEADERS: [&[u8; 4]; 3] = [&[0, 1, 0, 0], b"OTTO", b"ttcf"];

    let name = file.to_string_lossy().to_lowercase();
    let mut start = [0; 4];
    ["ttf", "otf", "ttc"].iter().any(|e| name.ends_with(e))
        && File::open(file).and_then(|mut f| f.read_exact(&mut start)).is_ok()
        && HEADERS.contains(&&start)
}

fn open_compatibility_settings() {
    let path = AppData::Player.executable_path();
    if path.is_file() {
        unsafe {
            let _ = SHObjectProperties(None, SHOP_FILEPATH, &HSTRING::from(path.as_path()), w!("Compatibility"));
        }
    } else {
        show_error(&tr(S::Common_RobloxNotInstalled));
    }
}

fn custom_font() -> El {
    let task = TextFontTask::new();
    let choose = icon_button(Symbol::DOCUMENT_ADD16, tr(S::Menu_Mods_Misc_CustomFont_Choose));
    let remove = button_styled(Some(Symbol::DELETE16), tr(S::Menu_Mods_Misc_CustomFont_Remove), Appearance::Danger);
    let refresh = {
        let (task, choose, remove) = (task.clone(), choose.clone(), remove.clone());
        move || {
            let has_font = !task.state().is_empty();
            choose.set_visible(!has_font);
            remove.set_visible(has_font);
        }
    };
    refresh();
    let (target, update) = (task.clone(), refresh.clone());
    choose.on_click(move || {
        let Some(file) = file_dialog::open_file(&tr(S::Menu_FontFiles), "*.ttf;*.otf;*.ttc") else { return };
        if is_font(&file) {
            target.set_state(file.to_string_lossy().into_owned());
            update();
        } else {
            show_error(&tr(S::Menu_Mods_Misc_CustomFont_Invalid));
        }
    });
    remove.on_click(move || {
        task.set_state(String::new());
        refresh();
    });
    stack().child(choose).child(remove)
}

pub fn create(_: &Rc<Navigation>) -> Page {
    let folder = card_action(
        Symbol::FOLDER24,
        action_text(S::Menu_Mods_OpenModsFolder_Title, &tr(S::Menu_Mods_OpenModsFolder_Description)),
        true,
    )
    .clicked(|| util::shell_execute_logged(&paths::modifications().to_string_lossy()));
    let help = card_action(Symbol::BOOK_QUESTION_MARK24, action_text(S::Common_Help, &tr(S::Menu_Mods_Help_Description)), true)
        .clicked(|| util::shell_execute_logged("https://corestrap.app/wiki/features/modding/"));
    let compatibility = fmt!(
        S::Menu_Mods_Misc_CompatibilitySettings_Description,
        "https://devblogs.microsoft.com/directx/demystifying-full-screen-optimizations/"
    );
    let compatibility =
        card_action(Symbol::WINDOW_WRENCH24, action_text(S::Menu_Mods_Misc_CompatibilitySettings_Title, &compatibility), true)
            .clicked(open_compatibility_settings);
    let actions = grid(&[STAR, STAR], &[AUTO, AUTO])
        .margin((0, 16, 0, 0))
        .child(folder.margin((0, 0, 4, 0)))
        .child(help.margin((4, 0, 0, 0)).column(1))
        .child(compatibility.margin((0, 8, 0, 0)).row(1).column_span(2));

    let cursor = CursorTypeTask::new();
    let current = cursor.state();
    let cursor = choice(&CursorType::SELECTIONS, current, 200, move |c| cursor.set_state(c));
    let emoji = EmojiFontTask::new();
    let current = emoji.state();
    let emoji = choice(EmojiType::ALL, current, 220, move |e| emoji.set_state(e));
    let preset = |task: Rc<ModPresetTask>| switch(task.state()).changed(move |on| task.set_state(on));

    page(
        stack()
            .child(description(S::Menu_Mods_Description))
            .child(actions)
            .child(section(S::Common_Presets))
            .child(option(
                tr(S::Menu_Mods_Presets_MouseCursor_Title),
                Some(&tr(S::Menu_Mods_Presets_MouseCursor_Description)),
                None,
                cursor,
            ))
            .child(option(
                tr(S::Menu_Mods_Presets_OldAvatarEditor_Title),
                Some(&tr(S::Menu_Mods_Presets_OldAvatarEditor_Description)),
                None,
                preset(ModPresetTask::old_avatar_background()),
            ))
            .child(option(
                tr(S::Menu_Mods_Presets_OldCharacterSounds_Title),
                Some(&tr(S::Menu_Mods_Presets_OldCharacterSounds_Description)),
                None,
                preset(ModPresetTask::old_character_sounds()),
            ))
            .child(option(
                tr(S::Menu_Mods_Presets_EmojiType_Title),
                Some(&tr(S::Menu_Mods_Presets_EmojiType_Description)),
                None,
                emoji,
            ))
            .child(section(S::Common_Miscellaneous))
            .child(option(tr(S::Menu_Mods_Misc_CustomFont_Title), None, None, custom_font())),
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts() {
        let folder = std::env::temp_dir().join(format!("carbonstrap-font-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let write = |name: &str, content: &[u8]| {
            let path = folder.join(name);
            std::fs::write(&path, content).unwrap();
            path
        };
        assert!(is_font(&write("a.TTF", &[0, 1, 0, 0, 9])) && is_font(&write("a.otf", b"OTTO...")));
        assert!(!is_font(&write("b.ttf", b"text")) && !is_font(&write("a.txt", b"OTTO")) && !is_font(&write("c.ttf", b"")));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
