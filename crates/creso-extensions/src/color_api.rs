//! JSON protocol for the standalone color provider. All offsets are UTF-8 bytes.

use std::sync::Arc;
use std::time::Duration;

use tempfile::TempPath;

use crate::{ExtensionError, host};

pub use creso_extension_api::color::{
    ColorMatch, ColorRequest, ColorResponse, MAX_MATCHES, MAX_SCAN_BYTES, VERSION,
};

const TIMEOUT: Duration = Duration::from_secs(4);
const MAX_LITERAL_BYTES: usize = 16 * 1024;

/// Executable from an approved color provider package.
#[derive(Debug, Clone)]
pub struct ColorProvider(Arc<TempPath>);

impl ColorProvider {
    pub(crate) fn from_binary(bytes: &[u8]) -> Result<Self, ExtensionError> {
        Ok(Self(Arc::new(host::temporary_executable(bytes)?)))
    }

    /// Scans a document in bounded snapshots. Run in the background.
    ///
    /// # Errors
    /// Fails if any snapshot cannot be processed by the provider.
    pub fn scan_document(&self, mut text: &str) -> Result<Vec<ColorMatch>, ExtensionError> {
        let mut offset = 0;
        let mut matches = Vec::new();
        while !text.is_empty() {
            let mut end = text.len().min(MAX_SCAN_BYTES);
            if end < text.len() {
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                if let Some(line_end) = text.get(..end).and_then(|chunk| chunk.rfind('\n')) {
                    end = line_end + 1;
                }
            }
            let (chunk, rest) = text.split_at(end);
            matches.extend(self.scan(chunk)?.into_iter().map(|mut color| {
                color.range.start += offset;
                color.range.end += offset;
                color
            }));
            offset += end;
            text = rest;
        }
        Ok(matches)
    }

    /// Scans the given text for color decorations. Run in the background.
    ///
    /// # Errors
    /// Fails if the provider does not respond or returns invalid ranges.
    pub fn scan(&self, text: &str) -> Result<Vec<ColorMatch>, ExtensionError> {
        if text.len() > MAX_SCAN_BYTES {
            return Err(ExtensionError::Provider(
                "Color scan input is too large".into(),
            ));
        }
        let ColorResponse::Matches { colors } =
            self.call(&ColorRequest::Scan { text: text.into() })?
        else {
            return Err(invalid_response());
        };
        let mut last_end = 0;
        if colors.len() > MAX_MATCHES
            || colors.iter().any(|color| {
                let range = &color.range;
                let valid = range.start >= last_end
                    && !range.is_empty()
                    && range.len() <= MAX_LITERAL_BYTES
                    && text.get(range.clone()).is_some();
                last_end = range.end;
                !valid
            })
        {
            return Err(invalid_response());
        }
        Ok(colors)
    }

    /// Asks the provider to rewrite a color in its original notation.
    ///
    /// # Errors
    /// Fails if the process or the replacement is invalid.
    pub fn format(&self, literal: &str, rgba: [u8; 4]) -> Result<Option<String>, ExtensionError> {
        let ColorResponse::Replacement { text } = self.call(&ColorRequest::Format {
            literal: literal.into(),
            rgba,
        })?
        else {
            return Err(invalid_response());
        };
        if text.as_ref().is_some_and(|text| {
            text.is_empty() || text.len() > MAX_LITERAL_BYTES || text.contains(['\r', '\n', '\0'])
        }) {
            return Err(invalid_response());
        }
        Ok(text)
    }

    fn call(&self, request: &ColorRequest<'_>) -> Result<ColorResponse, ExtensionError> {
        let mut command = std::process::Command::new(self.0.as_ref() as &std::path::Path);
        command.env_clear();
        host::run_json(command, request, TIMEOUT)
    }
}

fn invalid_response() -> ExtensionError {
    ExtensionError::Provider("Color provider returned invalid data".into())
}
