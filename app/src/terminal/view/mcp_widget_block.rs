//! Block-list card for MCP app widgets produced by a CLI agent running in this pane.
//!
//! Warp cannot render a widget's HTML in-process, so the block names each widget and its
//! origin and hands the actual rendering to the browser. Sits below the agent's own block so
//! the agent keeps owning the PTY.

use pathfinder_geometry::vector::vec2f;
use warpui::elements::{
    Border, ChildAnchor, ChildView, Container, CrossAxisAlignment, Empty, Flex, OffsetPositioning,
    ParentAnchor, ParentElement, ParentOffsetBounds, Stack,
};
use warpui::{
    AppContext, Element, Entity, SingletonEntity, TypedActionView, View, ViewContext, ViewHandle,
};

use crate::ai::blocklist::inline_action::mcp_widget_card::render_mcp_widget_card;
use crate::ai::mcp::ui_widget::McpUiWidget;
#[cfg(not(target_family = "wasm"))]
use crate::ai::mcp::ui_widget::open_target_for;
use crate::appearance::Appearance;
use crate::ui_components::icons::Icon;
use crate::view_components::action_button::{ActionButton, ButtonSize, NakedTheme};

const CARD_SPACING: f32 = 8.;
const BLOCK_VERTICAL_PADDING: f32 = 12.;

pub(crate) struct McpWidgetBlock {
    widgets: Vec<McpUiWidget>,
    /// One button per widget, in the same order. Built once here because a `ViewHandle` must
    /// not be created during render.
    open_buttons: Vec<ViewHandle<ActionButton>>,
    close_button: ViewHandle<ActionButton>,
    should_hide: bool,
}

impl McpWidgetBlock {
    pub(crate) fn new(widgets: Vec<McpUiWidget>, ctx: &mut ViewContext<Self>) -> Self {
        let open_buttons = (0..widgets.len())
            .map(|index| {
                ctx.add_typed_action_view(move |_ctx| {
                    ActionButton::new("Open widget", NakedTheme)
                        .with_icon(Icon::LinkExternal)
                        .with_size(ButtonSize::InlineActionHeader)
                        .with_tooltip("Open this MCP app widget in your browser")
                        .on_click(move |ctx| {
                            ctx.dispatch_typed_action(McpWidgetBlockAction::Open(index));
                        })
                })
            })
            .collect();

        let close_button = ctx.add_typed_action_view(|_ctx| {
            ActionButton::new("", NakedTheme)
                .with_icon(Icon::X)
                .with_size(ButtonSize::XSmall)
                .on_click(|ctx| {
                    ctx.dispatch_typed_action(McpWidgetBlockAction::Close);
                })
        });

        Self {
            widgets,
            open_buttons,
            close_button,
            should_hide: false,
        }
    }

    /// Appends newly recovered widgets, building a button for each.
    pub(crate) fn add_widgets(&mut self, widgets: Vec<McpUiWidget>, ctx: &mut ViewContext<Self>) {
        for widget in widgets {
            let index = self.widgets.len();
            let button = ctx.add_typed_action_view(move |_ctx| {
                ActionButton::new("Open widget", NakedTheme)
                    .with_icon(Icon::LinkExternal)
                    .with_size(ButtonSize::InlineActionHeader)
                    .with_tooltip("Open this MCP app widget in your browser")
                    .on_click(move |ctx| {
                        ctx.dispatch_typed_action(McpWidgetBlockAction::Open(index));
                    })
            });
            self.widgets.push(widget);
            self.open_buttons.push(button);
        }
        self.should_hide = false;
        ctx.notify();
    }
}

impl Entity for McpWidgetBlock {
    type Event = McpWidgetBlockEvent;
}

impl View for McpWidgetBlock {
    fn ui_name() -> &'static str {
        "McpWidgetBlock"
    }

    fn render(&self, app: &AppContext) -> Box<dyn Element> {
        if self.should_hide || self.widgets.is_empty() {
            return Empty::new().finish();
        }

        let theme = Appearance::handle(app).as_ref(app).theme();

        let mut content = Flex::column()
            .with_spacing(CARD_SPACING)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch);
        for (widget, open_button) in self.widgets.iter().zip(&self.open_buttons) {
            content.add_child(render_mcp_widget_card(widget, open_button, app));
        }

        let body = Container::new(content.finish())
            .with_horizontal_padding(*super::PADDING_LEFT)
            .with_vertical_padding(BLOCK_VERTICAL_PADDING)
            .with_border(
                Border::new(1.)
                    .with_sides(true, false, true, false)
                    .with_border_fill(theme.outline()),
            )
            .finish();

        Stack::new()
            .with_child(body)
            .with_positioned_child(
                ChildView::new(&self.close_button).finish(),
                OffsetPositioning::offset_from_parent(
                    vec2f(-8., 8.),
                    ParentOffsetBounds::ParentBySize,
                    ParentAnchor::TopRight,
                    ChildAnchor::TopRight,
                ),
            )
            .finish()
    }
}

impl TypedActionView for McpWidgetBlock {
    type Action = McpWidgetBlockAction;

    fn handle_action(&mut self, action: &Self::Action, ctx: &mut ViewContext<Self>) {
        match action {
            McpWidgetBlockAction::Open(index) => {
                let Some(widget) = self.widgets.get(*index) else {
                    return;
                };
                match open_target_for(widget) {
                    Ok(target) => ctx.open_url(&target),
                    Err(e) => log::warn!("Failed to prepare MCP widget for opening: {e:#}"),
                }
            }
            McpWidgetBlockAction::Close => {
                self.should_hide = true;
                ctx.emit(McpWidgetBlockEvent::Close);
                ctx.notify();
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum McpWidgetBlockAction {
    Open(usize),
    Close,
}

pub(crate) enum McpWidgetBlockEvent {
    Close,
}
