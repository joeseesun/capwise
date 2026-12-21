use cap_project::{CoverLayer, CoverTextStyle};
use gpui::{Context, Window};

use crate::editor_window::EditorWindow;

impl EditorWindow {
    pub(crate) fn cover_appearance(&self, card: usize, layer: usize) -> Option<&CoverLayer> {
        self.cover_layer(card, layer)
    }

    pub(crate) fn edit_cover_appearance(
        &mut self,
        card: usize,
        layer: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut CoverLayer, &mut CoverTextStyle) + 'static,
    ) {
        self.edit_cover_layer(card, layer, window, cx, move |layers, index| {
            let item = &mut layers[index];
            if item.locked {
                return;
            }
            if let Some(mut style) = item.kind.text_style() {
                change(item, &mut style);
                item.kind.set_text_style(style);
            }
        });
    }
}
