//! What the user asks of a running application outside of it.

use std::rc::Rc;

use super::{App, Application};

impl Application {
    /// Invokes a handler when the user quits the application outside of it, such as from its
    /// Dock icon on macOS. It returns whether the application quits now. Otherwise the
    /// handler quits it when it is ready. Not when the user logs out or the application quits
    /// itself.
    pub fn on_quit_request<F>(&self, mut callback: F) -> &Self
    where
        F: 'static + FnMut(&mut App) -> bool,
    {
        let this = Rc::downgrade(&self.0);
        let request = move || {
            let Some(app) = this.upgrade() else {
                return true;
            };
            let Ok(mut app) = app.try_borrow_mut() else {
                return true;
            };
            callback(&mut app)
        };
        self.0
            .borrow_mut()
            .platform
            .on_quit_request(Box::new(request));
        self
    }

    /// Invokes a handler when an already-running application is launched.
    /// On macOS, this can occur when the application icon is double-clicked or the app is launched via the dock.
    pub fn on_reopen<F>(&self, mut callback: F) -> &Self
    where
        F: 'static + FnMut(&mut App),
    {
        let this = Rc::downgrade(&self.0);
        self.0.borrow_mut().platform.on_reopen(Box::new(move || {
            if let Some(app) = this.upgrade() {
                callback(&mut app.borrow_mut());
            }
        }));
        self
    }
}
