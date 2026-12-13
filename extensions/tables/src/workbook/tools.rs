use super::{Book, WIDTH};
use crate::grid::display;
use creso_extension_api::editors::{Prompt, Shortcut, Tool};

fn button(id: &str, label: &str) -> Tool {
    Tool {
        id: id.into(),
        label: display(label),
        tooltip: None,
        disabled: false,
        toggled: false,
        prompt: None,
    }
}

impl Book {
    pub(super) fn tools(&self) -> Vec<Tool> {
        let sheets = self.session.book().sheets();
        let mut tools = Vec::new();
        if sheets.len() > 5 {
            tools.push(Tool {
                disabled: self.active == 0,
                ..button("prev", "‹")
            });
            let label = sheets.get(self.active).map_or("Sheet", |sheet| &sheet.name);
            tools.push(Tool {
                prompt: Some(Prompt {
                    placeholder: "Sheet number or name".into(),
                    shortcut: None,
                    keep_open: false,
                }),
                ..button(
                    "sheet",
                    &format!("{}/{} {label}", self.active + 1, sheets.len()),
                )
            });
            tools.push(Tool {
                disabled: self.active + 1 == sheets.len(),
                ..button("next", "›")
            });
        } else {
            for (i, sheet) in sheets.iter().enumerate() {
                let name = if sheet.hidden {
                    format!("{} (hidden)", sheet.name)
                } else {
                    sheet.name.clone()
                };
                tools.push(Tool {
                    toggled: self.active == i,
                    ..button(&format!("sheet-{i}"), &name)
                });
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
                Some(Prompt {
                    placeholder: placeholder.into(),
                    shortcut: Some(shortcut),
                    keep_open: false,
                })
            };
            tools.push(Tool {
                prompt: match id {
                    "edit" => field("Value or =formula", Shortcut::Edit),
                    "filter" => field("Rows containing…", Shortcut::Find),
                    "goto" => field("Cell address, e.g. C12", Shortcut::GoTo),
                    _ => None,
                },
                disabled: match id {
                    "filter" | "goto" => false,
                    "edit" => locked || self.height() == 0,
                    _ => locked || filtered,
                },
                toggled: id == "filter" && filtered,
                tooltip: match id {
                    "bold" => Some("Bold".into()),
                    "italic" => Some("Italic".into()),
                    "underline" => Some("Underline".into()),
                    "asc" | "desc" => {
                        Some("Sort selected rows, or all rows after the header".into())
                    }
                    _ => None,
                },
                ..button(id, label)
            });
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
