use super::*;
use crate::{
    activity::Activity,
    app::SETTINGS,
    i18n::{keys as S, tr},
    logger,
    ui::platform,
    util,
};

pub fn build(activity: &Activity) -> Rc<Window> {
    let data = activity.get();
    let shows_location = SETTINGS.with(|s| s.show_server_details);
    let location = text(tr(S::Common_Loading));
    let rows = grid(&[AUTO, STAR], &[AUTO, AUTO, AUTO]).margin((16, 8, 16, 16));
    let mut lines = vec![
        (S::ContextMenu_ServerInformation_Type, text(data.server_type.name())),
        (S::ContextMenu_ServerInformation_InstanceId, text(data.job_id.clone())),
    ];
    if shows_location {
        lines.push((S::ContextMenu_ServerInformation_Location, location.clone()));
    }
    for (index, (name, value)) in lines.into_iter().enumerate() {
        rows.add(&text(tr(name)).margin((0, 0, 16, 12)).vertical(Place::Center).row(index).0);
        rows.add(&value.wrap().foreground(Res::TextFillColorTertiary).row(index).column(1).0);
    }
    if shows_location {
        let activity = activity.clone();
        platform::run_async(
            move || activity.query_server_location().ok().flatten().filter(|l| !l.is_empty()),
            move |found| location.set(&found.unwrap_or_else(|| tr(S::Common_NotAvailable))),
        );
    }

    let (copy, close) = (button(tr(S::ContextMenu_ServerInformation_CopyInstanceId)), button(tr(S::Common_Close)));
    let window = form(
        Form { title: tr(S::ContextMenu_ServerInformation_Title), width: 420.0, icon: true },
        &rows,
        Some(footer(button_row([copy.clone(), close.clone()]))),
    );
    copy.on_click(move || {
        if let Err(e) = util::set_clipboard_text(&data.job_id) {
            logger::write_exception("ServerInformation::CopyInstanceId", &e);
        }
    });
    window.set_cancel(&close);
    close.on_click(on_window(&window, |w| w.close()));
    window
}
