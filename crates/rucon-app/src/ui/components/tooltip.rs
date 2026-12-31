//! Reusable styled tooltip card and VALORANT stat acronym glossary.

use super::{bold, label};
use crate::ui::theme::colors;
use gpui::{prelude::*, *};

struct TooltipCard {
    title: SharedString,
    detail: SharedString,
}

impl Render for TooltipCard {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().pl(px(10.)).pt(px(16.)).child(
            div()
                .max_w(px(300.))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(6.))
                .bg(rgb(colors::BG_TOOLTIP))
                .border_1()
                .border_color(rgb(colors::BTN_BORDER_ACTIVE))
                .shadow_md()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(bold(self.title.clone(), 12., colors::TEXT_PRIMARY))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(colors::TEXT_SECONDARY))
                        .child(self.detail.clone()),
                ),
        )
    }
}

/// Builds a consistently styled tooltip view with a bold title and detail line.
pub(crate) fn tooltip_view(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    cx: &mut App,
) -> AnyView {
    let title = title.into();
    let detail = detail.into();
    cx.new(|_| TooltipCard { title, detail }).into()
}

/// Human-readable title and description for stat table and card acronyms.
pub(crate) fn stat_glossary(term: &str) -> Option<(&'static str, &'static str)> {
    match term {
        "RANK" => Some((
            "Competitive Rank",
            "Current act rank & RR (or match rank in Competitive history)",
        )),
        "K/D" => Some(("Kill / Death Ratio", "Total kills divided by deaths")),
        "WIN %" => Some(("Win Rate", "Percentage of recent matches won")),
        "ACS" => Some((
            "Average Combat Score",
            "Combat score per round (total score in Deathmatch)",
        )),
        "HS %" => Some((
            "Headshot Percentage",
            "Percentage of landed shots that hit the head",
        )),
        "ADR" => Some((
            "Average Damage per Round",
            "Total damage dealt divided by rounds played",
        )),
        "K / D / A" => Some((
            "Kills / Deaths / Assists",
            "Combat scoreline for this match",
        )),
        "K" => Some(("Kills", "Total enemies eliminated")),
        "D" => Some(("Deaths", "Total times eliminated")),
        "A" => Some(("Assists", "Total damaging or utility assists")),
        "PEAK" => Some(("Peak Rank", "Highest competitive rank achieved")),
        _ => None,
    }
}

/// Label that highlights on hover and reveals a glossary tooltip for stat acronyms.
pub(crate) fn glossary_label(
    id: impl Into<ElementId>,
    text: &'static str,
    size: f32,
    color: u32,
    is_bold: bool,
) -> AnyElement {
    let base = if is_bold {
        bold(text, size, color)
    } else {
        label(text, size, color)
    };
    let Some((title, detail)) = stat_glossary(text) else {
        return base.into_any_element();
    };
    base.id(id)
        .border_b_1()
        .border_color(rgba(0x0000_0000))
        .hover(|s| {
            s.text_color(rgb(colors::TEXT_PRIMARY))
                .border_color(rgb(colors::TEXT_MUTED))
        })
        .tooltip(move |_, cx| tooltip_view(title, detail, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::stat_glossary;

    #[test]
    fn stat_glossary_covers_all_table_and_card_acronyms() {
        for term in [
            "RANK",
            "K/D",
            "WIN %",
            "ACS",
            "HS %",
            "ADR",
            "K / D / A",
            "K",
            "D",
            "A",
            "PEAK",
        ] {
            let (title, detail) = stat_glossary(term).unwrap_or_else(|| panic!("missing {term}"));
            assert!(!title.is_empty() && !detail.is_empty());
        }
        assert!(stat_glossary("PLAYER").is_none());
    }
}
