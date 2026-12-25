//! Settings that are files rather than values. Changes are only carried out when the settings are saved.

use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

use indexmap::IndexMap;

use crate::{
    assets,
    enums::{Choice, CursorType, EmojiType},
    error::Result,
    fmt, frontend, http,
    i18n::{keys as S, tr},
    logger, paths, ui,
    util::{
        filesystem::{assert_read_only, delete_file},
        hash, shortcut,
    },
};

pub trait Task {
    fn name(&self) -> &str;
    fn changed(&self) -> bool;
    fn execute(self: Rc<Self>) -> Result<()>;
}

thread_local! {
    static PENDING: RefCell<IndexMap<String, Rc<dyn Task>>> = RefCell::default();
}

/// Tasks with changes that haven't been carried out
pub fn pending() -> Vec<Rc<dyn Task>> {
    PENDING.with_borrow(|p| p.values().cloned().collect())
}

pub fn clear_pending() {
    PENDING.with_borrow_mut(IndexMap::clear);
}

fn update_pending(task: Rc<dyn Task>) {
    PENDING.with_borrow_mut(|pending| {
        if task.changed() {
            pending.insert(task.name().to_owned(), task);
        } else {
            pending.shift_remove(task.name());
        }
    });
}

/// The state on the disk and the one that was chosen
struct Value<T> {
    original: RefCell<T>,
    new: RefCell<T>,
}

impl<T: Clone + PartialEq> Value<T> {
    fn new(value: T) -> Self {
        Self { original: RefCell::new(value.clone()), new: RefCell::new(value) }
    }

    fn get(&self) -> T {
        self.new.borrow().clone()
    }

    fn changed(&self) -> bool {
        *self.new.borrow() != *self.original.borrow()
    }

    fn set_new(&self, value: T) {
        *self.new.borrow_mut() = value;
    }

    fn set_original(&self, value: T) {
        *self.original.borrow_mut() = value.clone();
        *self.new.borrow_mut() = value;
    }
}

/// A file of the app that belongs in the modifications folder
#[derive(Clone, Copy)]
pub struct PresetFile {
    pub path: &'static str,
    pub content: &'static [u8],
}

impl PresetFile {
    fn full_path(&self) -> PathBuf {
        paths::modifications().join(self.path)
    }

    fn matches(&self) -> bool {
        fs::read(self.full_path()).is_ok_and(|content| content == self.content)
    }

    fn write(&self) -> Result<()> {
        write_file(&self.full_path(), self.content)
    }

    fn delete(&self) -> Result<()> {
        assert_read_only(&self.full_path());
        // there is nothing to do if the folder is missing as well
        if self.full_path().exists() { delete_file(&self.full_path()) } else { Ok(()) }
    }
}

fn write_file(path: &Path, content: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    assert_read_only(path);
    Ok(fs::write(path, content)?)
}

/// Setting a new state makes the task pending if it differs from what is on the disk
macro_rules! task_state {
    ($type:ty, $state:ty) => {
        impl $type {
            pub fn state(&self) -> $state {
                self.value.get()
            }

            pub fn set_state(self: &Rc<Self>, state: $state) {
                self.value.set_new(state);
                update_pending(self.clone());
            }
        }
    };
}

pub struct ModPresetTask {
    name: String,
    files: Vec<PresetFile>,
    value: Value<bool>,
}

task_state!(ModPresetTask, bool);

impl ModPresetTask {
    fn new(name: &str, files: Vec<PresetFile>) -> Rc<Self> {
        let value = Value::new(files.iter().any(PresetFile::matches));
        Rc::new(Self { name: format!("ModPreset.{name}"), files, value })
    }

    pub fn old_avatar_background() -> Rc<Self> {
        Self::new("OldAvatarBackground", vec![PresetFile { path: "ExtraContent\\places\\Mobile.rbxl", content: assets::OLD_AVATAR_BACKGROUND }])
    }

    pub fn old_character_sounds() -> Rc<Self> {
        let files = [
            ("content\\sounds\\action_footsteps_plastic.mp3", assets::SOUND_OLD_WALK),
            ("content\\sounds\\action_jump.mp3", assets::SOUND_OLD_JUMP),
            ("content\\sounds\\action_get_up.mp3", assets::SOUND_OLD_GET_UP),
            ("content\\sounds\\action_falling.mp3", assets::SOUND_EMPTY),
            ("content\\sounds\\action_jump_land.mp3", assets::SOUND_EMPTY),
            ("content\\sounds\\action_swim.mp3", assets::SOUND_EMPTY),
            ("content\\sounds\\impact_water.mp3", assets::SOUND_EMPTY),
        ];
        Self::new("OldCharacterSounds", files.map(|(path, content)| PresetFile { path, content }).into())
    }
}

impl Task for ModPresetTask {
    fn name(&self) -> &str {
        &self.name
    }

    fn changed(&self) -> bool {
        self.value.changed()
    }

    fn execute(self: Rc<Self>) -> Result<()> {
        if !self.changed() {
            return Ok(());
        }

        let enable = self.state();
        for file in &self.files {
            match (enable, file.matches()) {
                (true, false) => file.write()?,
                (false, true) => file.delete()?,
                _ => {}
            }
        }

        self.value.set_original(enable);
        Ok(())
    }
}

/// The preset that replaces the mouse cursors
pub struct CursorTypeTask {
    value: Value<CursorType>,
}

task_state!(CursorTypeTask, CursorType);

fn cursor_files(cursor: CursorType) -> Option<[PresetFile; 2]> {
    let (near, far) = match cursor {
        CursorType::Default => return None,
        CursorType::From2006 => (assets::CURSOR_2006, assets::CURSOR_2006_FAR),
        CursorType::From2013 => (assets::CURSOR_2013, assets::CURSOR_2013_FAR),
    };
    Some([
        PresetFile { path: "content\\textures\\Cursors\\KeyboardMouse\\ArrowCursor.png", content: near },
        PresetFile { path: "content\\textures\\Cursors\\KeyboardMouse\\ArrowFarCursor.png", content: far },
    ])
}

impl CursorTypeTask {
    pub fn new() -> Rc<Self> {
        let current = CursorType::ALL.iter().copied().find(|c| cursor_files(*c).is_some_and(|files| files.iter().any(PresetFile::matches)));
        Rc::new(Self { value: Value::new(current.unwrap_or_default()) })
    }
}

impl Task for CursorTypeTask {
    fn name(&self) -> &str {
        "ModPreset.CursorType"
    }

    fn changed(&self) -> bool {
        self.value.changed()
    }

    fn execute(self: Rc<Self>) -> Result<()> {
        let state = self.state();

        if let Some(files) = cursor_files(state) {
            for file in files.iter().filter(|f| !f.matches()) {
                file.write()?;
            }
        } else {
            for file in cursor_files(CursorType::From2006).into_iter().flatten() {
                file.delete()?;
            }
        }

        self.value.set_original(state);
        Ok(())
    }
}

pub struct EmojiFontTask {
    value: Value<EmojiType>,
}

task_state!(EmojiFontTask, EmojiType);

fn emoji_font_path() -> PathBuf {
    paths::modifications().join("content\\fonts\\TwemojiMozilla.ttf")
}

/// The known emoji font that is installed
fn installed_emoji_font() -> Option<EmojiType> {
    let installed = hash::from_file(&emoji_font_path()).ok()?;
    EmojiType::ALL.iter().copied().find(|e| e.file().is_some_and(|(hash, _)| hash == installed))
}

impl EmojiFontTask {
    pub fn new() -> Rc<Self> {
        Rc::new(Self { value: Value::new(installed_emoji_font().unwrap_or_default()) })
    }
}

impl Task for EmojiFontTask {
    fn name(&self) -> &str {
        "ModPreset.EmojiFont"
    }

    fn changed(&self) -> bool {
        self.value.changed()
    }

    fn execute(self: Rc<Self>) -> Result<()> {
        const LOG_IDENT: &str = "EmojiModPresetTask::Execute";

        let state = self.state();
        let installed = installed_emoji_font();

        if let Some((_, url)) = state.file().filter(|_| installed != Some(state)) {
            let path = emoji_font_path();
            let download = move || -> Result<()> {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                assert_read_only(&path);
                http::download(&url, &path)
            };

            ui::run_async(download, move |result| match result {
                Ok(()) => self.value.set_original(state),
                Err(e) => {
                    logger::write_exception(LOG_IDENT, &e);
                    frontend::show_connectivity_dialog(
                        &fmt!(S::Dialog_Connectivity_UnableToConnect, "GitHub"),
                        &format!("{}\n\n{}", tr(S::Menu_Mods_Presets_EmojiType_Error), tr(S::Dialog_Connectivity_TryAgainLater)),
                        frontend::Image::Warning,
                        &e,
                    );
                }
            });
        } else if installed.is_some() {
            assert_read_only(&emoji_font_path());
            delete_file(&emoji_font_path())?;
            self.value.set_original(state);
        }

        Ok(())
    }
}

/// The font that replaces all others. The state is the path of the font, or empty.
pub struct TextFontTask {
    value: Value<String>,
}

task_state!(TextFontTask, String);

impl TextFontTask {
    pub fn new() -> Rc<Self> {
        let font = paths::custom_font();
        Rc::new(Self { value: Value::new(if font.is_file() { font.to_string_lossy().into_owned() } else { String::new() }) })
    }
}

impl Task for TextFontTask {
    fn name(&self) -> &str {
        "ModPreset.TextFont"
    }

    fn changed(&self) -> bool {
        self.value.changed()
    }

    fn execute(self: Rc<Self>) -> Result<()> {
        let state = self.state();
        let font = paths::custom_font();

        if state.is_empty() {
            if font.is_file() {
                assert_read_only(&font);
                fs::remove_file(font)?;
            }
        } else if !crate::util::same_path(Path::new(&state), &font) && Path::new(&state).is_file() {
            if let Some(parent) = font.parent() {
                fs::create_dir_all(parent)?;
            }
            assert_read_only(&font);
            fs::copy(&state, font)?;
        }

        self.value.set_original(state);
        Ok(())
    }
}

pub struct ExtractIconsTask {
    path: PathBuf,
    value: Value<bool>,
}

task_state!(ExtractIconsTask, bool);

impl ExtractIconsTask {
    pub fn new() -> Rc<Self> {
        let path = paths::base().join(tr(S::Paths_Icons));
        let value = Value::new(path.is_dir());
        Rc::new(Self { path, value })
    }
}

impl Task for ExtractIconsTask {
    fn name(&self) -> &str {
        "ExtractIcons"
    }

    fn changed(&self) -> bool {
        self.value.changed()
    }

    fn execute(self: Rc<Self>) -> Result<()> {
        if self.state() {
            fs::create_dir_all(&self.path)?;
            for (name, content) in assets::ICONS {
                write_file(&self.path.join(name), content)?;
            }
        } else if self.path.is_dir() {
            fs::remove_dir_all(&self.path)?;
        }

        self.value.set_original(self.state());
        Ok(())
    }
}

pub struct ShortcutTask {
    name: String,
    path: PathBuf,
    arguments: &'static str,
    value: Value<bool>,
}

task_state!(ShortcutTask, bool);

impl ShortcutTask {
    pub fn new(name: &str, folder: PathBuf, link_name: &str, arguments: &'static str) -> Rc<Self> {
        let path = folder.join(format!("{link_name}.lnk"));
        let value = Value::new(path.is_file());
        Rc::new(Self { name: format!("Shortcut.{name}"), path, arguments, value })
    }
}

impl Task for ShortcutTask {
    fn name(&self) -> &str {
        &self.name
    }

    fn changed(&self) -> bool {
        self.value.changed()
    }

    fn execute(self: Rc<Self>) -> Result<()> {
        if self.state() {
            shortcut::create(&paths::application(), self.arguments, &self.path);
        } else {
            delete_file(&self.path)?;
        }

        self.value.set_original(self.state());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    struct Fake(Cell<u32>, Value<bool>);

    impl Task for Fake {
        fn name(&self) -> &str {
            "Fake"
        }
        fn changed(&self) -> bool {
            self.1.changed()
        }
        fn execute(self: Rc<Self>) -> Result<()> {
            self.0.set(self.0.get() + 1);
            self.1.set_original(self.1.get());
            Ok(())
        }
    }

    #[test]
    fn only_changes_are_pending() {
        let task = Rc::new(Fake(Cell::new(0), Value::new(false)));
        task.1.set_new(true);
        update_pending(task.clone());
        assert_eq!(pending().len(), 1);
        task.1.set_new(false);
        update_pending(task.clone());
        assert!(pending().is_empty());
        task.1.set_new(true);
        update_pending(task.clone());
        for task in pending() {
            task.execute().unwrap();
        }
        clear_pending();
        assert!(task.0.get() == 1 && !task.changed() && pending().is_empty());
    }
}
