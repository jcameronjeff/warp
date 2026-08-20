//! Native card for an MCP app widget.
//!
//! Warp cannot render a widget's HTML in-process, so the card states what the widget is and
//! where it came from and delegates the actual rendering to the user's browser. Shared by
//! agent-mode MCP tool results and the CLI-agent widget pane so both surfaces look identical.

use warpui::elements::{
    Border, ChildView, ConstrainedBox, Container, CornerRadius, CrossAxisAlignment, Expanded, Flex,
    MainAxisAlignment, MainAxisSize, Padding, ParentElement, Radius, Text,
};
use warpui::fonts::{Properties, Weight};
use warpui::{AppContext, Element, SingletonEntity, ViewHandle};

use crate::ai::mcp::ui_widget::McpUiWidget;
use crate::appearance::Appearance;
use crate::ui_components::icons::Icon;
use crate::view_components::action_button::ActionButton;

const CARD_PADDING: f32 = 8.;
const CARD_CORNER_RADIUS: f32 = 7.;
const SUBTITLE_FONT_SIZE: f32 = 11.;
const ICON_SIZE: f32 = 14.;

/// Renders the widget's identity plus the caller-owned button that opens it externally.
///
/// The button is passed in rather than built here because a `ViewHandle` must be created once
/// on the owning view, not on every render.
pub(crate) fn render_mcp_widget_card(
    widget: &McpUiWidget,
    open_button: &ViewHandle<ActionButton>,
    app: &AppContext,
) -> Box<dyn Element> {
    let appearance = Appearance::handle(app).as_ref(app);
    let theme = appearance.theme();

    let icon = ConstrainedBox::new(
        Icon::LayoutAlt01
            .to_warpui_icon(theme.nonactive_ui_text_color())
            .finish(),
    )
    .with_width(ICON_SIZE)
    .with_height(ICON_SIZE)
    .finish();

    let header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::Start)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(Container::new(icon).with_padding_right(6.).finish())
        .with_child(
            Text::new(
                widget.title.clone(),
                appearance.ui_font_family(),
                appearance.ui_font_size(),
            )
            .with_style(Properties::default().weight(Weight::Semibold))
            .with_color(theme.active_ui_text_color().into_solid())
            .finish(),
        )
        .with_child(Expanded::new(1., Flex::row().finish()).finish())
        .with_child(ChildView::new(open_button).finish())
        .finish();

    let subtitle = Text::new(
        widget.subtitle(),
        appearance.monospace_font_family(),
        SUBTITLE_FONT_SIZE,
    )
    .with_color(theme.nonactive_ui_text_color().into_solid())
    .finish();

    let body = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(header)
        .with_child(Container::new(subtitle).with_padding_top(2.).finish())
        .finish();

    Container::new(body)
        .with_padding(Padding::uniform(CARD_PADDING))
        .with_background(theme.surface_1())
        .with_border(Border::all(1.).with_border_fill(theme.outline()))
        .with_corner_radius(CornerRadius::with_all(Radius::Pixels(CARD_CORNER_RADIUS)))
        .finish()
}
