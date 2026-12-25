use std::{cell::Cell, rc::Rc, time::Duration};

use super::*;
use crate::{
    app::{PROJECT_NAME, SETTINGS, VERSION, urls},
    enums::NextAction,
    error::Result,
    fmt, http,
    i18n::{keys as S, tr},
    logger,
    ui::{
        gfx::Animated,
        image::Image as Bitmap,
        platform,
        text::{MEDIUM, Symbol},
    },
    util::time::DateTime,
};

const MAX_NEWS: usize = 2;

struct News {
    title: String,
    date: String,
    link: String,
    /// Only the first one has its picture shown
    picture: Option<Vec<u8>>,
}

/// The entries of an RSS or Atom feed: title, date, address and picture
fn parse_feed(feed: &str) -> Result<Vec<(String, Option<DateTime>, String, Option<String>)>> {
    let document = roxmltree::Document::parse(feed).map_err(|e| Error::other(e.to_string()))?;
    let entries = document.descendants().filter(|n| matches!(n.tag_name().name(), "item" | "entry"));
    Ok(entries
        .map(|item| {
            let child = |names: &[&str]| item.children().find(|c| names.contains(&c.tag_name().name()));
            let content = |names: &[&str]| child(names).and_then(|c| c.text()).unwrap_or_default().trim().to_owned();
            let link = child(&["link"]);
            let address = link.and_then(|l| l.attribute("href")).map_or_else(|| content(&["link"]), str::to_owned);
            let date = content(&["pubDate", "published", "updated"]);
            let picture = item
                .descendants()
                .find(|c| {
                    let name = c.tag_name().name();
                    name == "thumbnail"
                        || matches!(name, "enclosure" | "content") && c.attribute("type").is_none_or(|t| t.starts_with("image"))
                            && c.attribute("url").is_some()
                })
                .and_then(|c| c.attribute("url"))
                .map(str::to_owned);
            (content(&["title"]), DateTime::parse_rfc822(&date).or_else(|| DateTime::parse_iso(&date)), address, picture)
        })
        .collect())
}

fn load_news() -> Result<Vec<News>> {
    let feed = parse_feed(&http::get_string(urls::NEWSFEED)?)?;
    Ok(feed
        .into_iter()
        .take(MAX_NEWS)
        .enumerate()
        .map(|(index, (title, date, link, picture))| News {
            title,
            date: date.map(|d| d.format_long_date()).unwrap_or_default(),
            link,
            picture: picture.filter(|_| index == 0).and_then(|url| http::get_bytes(&url).ok()),
        })
        .collect())
}

fn link(label: &str, address: &str) -> El {
    markdown(&format!("[{label}]({address})")).font_size(12).el().clone()
}

fn news_panel(news: &[News]) -> El {
    let list = stack();
    for item in news {
        let picture: Option<Bitmap> = item.picture.as_ref().and_then(|p| Picture::load(p).ok());
        list.add(
            &stack()
                .child_if(picture.map(|p| image(Some(p)).margin((0, 0, 0, 8))))
                .child(markdown(&format!("[{}]({})", item.title.replace(['[', ']'], ""), item.link)).trim().font_size(16))
                .child(text(item.date.clone()).font_size(12))
                .child(separator().margin((0, 5))),
        );
    }
    list.child(link(&tr(S::LaunchMenu_News_More), urls::NEWS))
}

/// The symbol and the name of the app
pub fn wordmark() -> El {
    row()
        .horizontal(Place::Center)
        .child(image(Picture::load(assets::APP_ICON).ok()).width(48).height(48).margin((0, 0, 14, 0)))
        .child(text("CarbonStrap").font_size(30).weight(600).vertical(Place::Center))
}

pub(super) fn build(action: &Rc<Cell<NextAction>>) -> (Rc<Window>, El) {
    let window = Window::new(Options {
        title: PROJECT_NAME.to_owned(),
        height: 420.0,
        size_to: SizeTo::Width,
        icon: Picture::load(assets::APP_ICON).ok(),
        ..Default::default()
    });
    let (bar, _) = title_bar(&window, PROJECT_NAME, TitleBarOptions { icon: true, ..Default::default() });
    let choose = |next: NextAction| {
        let action = action.clone();
        on_window(&window, move |w| {
            action.set(next);
            w.close();
        })
    };

    let launcher = |picture: &[u8], name: String, next: NextAction| {
        let start = button_styled(Some(Symbol::PLAY28_FILLED), "Launch", Appearance::Primary);
        card(
            grid(&[AUTO, STAR, AUTO], &[])
                .child(image(Picture::load(picture).ok()).width(36))
                .child(text(name).font_size(17).margin((12, 0, 0, 0)).vertical(Place::Center).column(1))
                .child(start.clicked(choose(next)).vertical(Place::Center).column(2)),
        )
    };
    let settings = link_button(Symbol::SETTINGS28, tr(S::Common_Settings))
        .margin((0, 16, 0, 0))
        .horizontal(Place::Center)
        .clicked(choose(NextAction::LaunchSettings));
    let main = stack()
        .max_width(360)
        .margin((0, 0, 0, 32))
        .row(1)
        .child(launcher(assets::ROBLOX_PLAYER, tr(S::Common_RobloxPlayer), NextAction::LaunchRoblox))
        .child(launcher(assets::ROBLOX_STUDIO, tr(S::Common_RobloxStudio), NextAction::LaunchRobloxStudio).margin((0, 16, 0, 0)))
        .child(settings);

    let about = text(tr(S::Menu_About_Title)).font_size(12).foreground(Res::SystemAccentColorSecondary).el().clone();
    let about = about.margin((12, 0, 0, 0)).with(|p| p.cursor = Some(Cursor::Hand));
    let about = clickable(about, |_| Look::default()).clicked(crate::ui::about::show);
    let strip = grid(&[STAR, AUTO], &[])
        .row(2)
        .child(
            row()
                .vertical(Place::Center)
                .child(text(fmt!(S::Menu_About_Version, VERSION)).font_size(12).foreground(Res::TextFillColorTertiary))
                .child(about),
        )
        .child(
            row()
                .column(1)
                .vertical(Place::Center)
                .child(link("Website", urls::WEBSITE))
                .child(link(&tr(S::Common_Help), urls::HELP).margin((12, 0, 0, 0))),
        );
    let left = grid(&[STAR], &[AUTO, STAR, AUTO])
        .margin(16)
        .width(480)
        .child(wordmark().margin((0, 26, 0, 30)))
        .child(main)
        .child(strip);

    let news = panel().visible(false);
    let right = stack()
        .margin((16, 0, 16, 16))
        .width(260)
        .visible(SETTINGS.with(|s| s.show_newsfeed))
        .child(text(tr(S::LaunchMenu_News_WhatsNew)).font_size(24).weight(MEDIUM).margin((0, 0, 0, 12)))
        .child(news.clone());
    let content = grid(&[AUTO], &[AUTO, STAR]).child(bar).child(row().row(1).child(left).child(right));
    window.content.add(&content);
    (window, news)
}

pub fn show() -> NextAction {
    let action = Rc::new(Cell::new(NextAction::Terminate));
    let (window, panel) = build(&action);

    if SETTINGS.with(|s| s.show_newsfeed) {
        platform::run_async(load_news, move |result| match result {
            Ok(news) => {
                panel.set_children([news_panel(&news)]);
                platform::set_timeout(Duration::from_millis(250), move || {
                    let fade = Animated::starting_at(0.0);
                    panel.set_motion(move |canvas, _| (Matrix::identity(), fade.get(canvas, 1.0, Duration::from_millis(200))));
                    panel.set_visible(true);
                });
            }
            Err(e) => {
                logger::write_line("LaunchMenuDialog::LoadNews", "Failed to fetch news");
                logger::write_exception("LaunchMenuDialog::LoadNews", &e);
            }
        });
    }

    window.show_dialog();
    action.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feeds() {
        let rss = r#"<rss xmlns:media="http://search.yahoo.com/mrss/"><channel><title>x</title><item><title>First</title>
            <link>https://a.example/1</link><pubDate>Fri, 28 Nov 2025 10:00:00 GMT</pubDate>
            <media:content url="https://a.example/1.png" medium="image"/></item></channel></rss>"#;
        let items = parse_feed(rss).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].0, "First");
        assert!(items[0].1.is_some());
        assert_eq!(items[0].2, "https://a.example/1");
        assert_eq!(items[0].3.as_deref(), Some("https://a.example/1.png"));
        assert!(parse_feed("nonsense").is_err());
    }
}
