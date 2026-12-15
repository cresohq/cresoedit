//! Requests of panel views: pages of rows and the events that a row, header action or form
//! sends. Both block; run them on a background executor.

use creso_extension_api::ui::panel::{EventParams, PanelEvent, Rows, RowsParams};
use creso_extension_api::ui::{self, Activation, method};

use super::{LiveViews, ViewKind};
use crate::ExtensionError;

impl LiveViews {
    /// Fetches `limit` rows of the panel `view` from `offset` on. Blocks.
    ///
    /// # Errors
    /// Fails when `view` is no panel, the request breaks the limits, the session fails or the
    /// page breaks the limits.
    pub fn panel_rows(
        &self,
        view: &str,
        offset: usize,
        limit: usize,
        query: &str,
    ) -> Result<Rows, ExtensionError> {
        self.panel(view)?;
        let params = RowsParams {
            view: view.to_owned(),
            offset,
            limit,
            query: query.to_owned(),
        };
        if !params.is_valid() {
            return Err(ExtensionError::Provider("Invalid row request".into()));
        }
        let rows: Rows = self.request(method::PANEL_ROWS, &params)?;
        rows.validate(limit)
            .map_err(|_| ExtensionError::InvalidResponse)?;
        Ok(rows)
    }

    /// Reports a row selection, header action or form submission of the panel `view`. Blocks.
    ///
    /// # Errors
    /// Fails when `view` is no panel, the session fails or the answer breaks the limits.
    pub fn panel_event(&self, view: &str, event: PanelEvent) -> Result<Activation, ExtensionError> {
        self.panel(view)?;
        let activation: Activation = self.request(
            method::PANEL_EVENT,
            &EventParams {
                view: view.to_owned(),
                event,
            },
        )?;
        if activation
            .message
            .as_deref()
            .is_some_and(|text| !ui::valid_text(text, ui::MAX_TEXT))
        {
            return Err(ExtensionError::InvalidResponse);
        }
        Ok(activation)
    }

    fn panel(&self, view: &str) -> Result<(), ExtensionError> {
        if self.kind(view)? == ViewKind::Panel {
            Ok(())
        } else {
            Err(ExtensionError::Provider("Not a panel".into()))
        }
    }
}
