use super::{Book, WIDTH};
use crate::grid::display;
use creso_extension_api::editors::{Prompt, Shortcut, Tool};

fn button(id: &str, label: &str) -> Tool {
    Tool::new(id, display(label))
}

impl Book {
    pub(super) fn tools(&self) -> Vec<Tool> {
        let sheets = self.session.book().sheets();
        let mut tools = Vec::new();
        if sheets.len() > 5 {
            tools.push(button("prev", "‹").with_disabled(self.active == 0));
            let label = sheets.get(self.active).map_or("Sheet", |sheet| &sheet.name);
            tools.push(
                button(
                    "sheet",
                    &format!("{}/{} {label}", self.active + 1, sheets.len()),
                )
                .with_prompt(Prompt::new("Sheet number or name")),
            );
            tools.push(button("next", "›").with_disabled(self.active + 1 == sheets.len()));
        } else {
            for (i, sheet) in sheets.iter().enumerate() {
                let name = if sheet.hidden {
                    format!("{} (hidden)", sheet.name)
                } else {
                    sheet.name.clone()
                };
                tools.push(button(&format!("sheet-{i}"), &name).with_toggled(self.active == i));
            }
        }
        let filtered = self.view.matches.is_some();
        let locked = self.session.read_only_reason().is_some()
            || self.sheet().is_some_and(|s| s.read_only_reason().is_some());
        for (id, label) in [
            ("edit", "Edit"),
            ("bold", "B"),
            ("italic", "I"),
            ("underline", "U"),
            ("row", "+ Row"),
            ("asc", "Sort ↑"),
            ("desc", "Sort ↓"),
            ("filter", "Filter"),
            ("goto", "Go to"),
        ] {
            let field = |placeholder: &str, shortcut| {
                Some(Prompt::new(placeholder).with_shortcut(shortcut))
            };
            let mut tool = button(id, label);
            tool.prompt = match id {
                "edit" => field("Value or =formula", Shortcut::Edit),
                "filter" => field("Rows containing…", Shortcut::Find),
                "goto" => field("Cell address, e.g. C12", Shortcut::GoTo),
                _ => None,
            };
            tool.disabled = match id {
                "filter" | "goto" => false,
                "edit" => locked || self.height() == 0,
                _ => locked || filtered,
            };
            tool.toggled = id == "filter" && filtered;
            tool.tooltip = match id {
                "bold" => Some("Bold".into()),
                "italic" => Some("Italic".into()),
                "underline" => Some("Underline".into()),
                "asc" | "desc" => Some("Sort selected rows, or all rows after the header".into()),
                _ => None,
            };
            tools.push(tool);
        }
        if filtered {
            tools.push(button("clear", "Clear Filter"));
        }
        if self.view.first > 0 {
            tools.push(button("left", "‹ Columns"));
        }
        if self.view.first + WIDTH < self.columns() {
            tools.push(button("right", "Columns ›"));
        }
        tools
    }
}
