//! The window that a page is in, which no screen shows. GTK has such a one, but WebKit takes a page in it for one that
//! is in no window, and never starts a film there.

use gtk::{Allocation, gdk, glib, prelude::*, subclass::prelude::*};

mod own {
    use super::*;

    #[derive(Default)]
    pub struct Around;

    #[glib::object_subclass]
    impl ObjectSubclass for Around {
        const NAME: &'static str = "BoiteAround";
        type Type = super::Around;
        type ParentType = gtk::Window;
    }

    impl ObjectImpl for Around {}

    impl WidgetImpl for Around {
        fn realize(&self) {
            let around = self.obj();
            let place = around.allocation();
            let window = gdk::Window::new(
                None,
                &gdk::WindowAttr {
                    event_mask: around.events() | gdk::EventMask::EXPOSURE_MASK,
                    width: place.width().max(1),
                    height: place.height().max(1),
                    visual: around.visual(),
                    window_type: gdk::WindowType::Offscreen,
                    ..Default::default()
                },
            );
            around.set_realized(true);
            around.register_window(&window);
            around.set_window(window);
        }

        fn size_allocate(&self, place: &Allocation) {
            let around = self.obj();
            around.set_allocation(place);
            if let Some(window) = around.window() {
                window.move_resize(0, 0, place.width(), place.height());
            }
            if let Some(child) = around.child() {
                child.size_allocate(place);
            }
        }
    }

    impl ContainerImpl for Around {
        /// It is as large as it was told, whatever is in it.
        fn check_resize(&self) {
            let around = self.obj();
            let (wide, tall) = around.default_size();
            around.size_allocate(&Allocation::new(0, 0, wide.max(1), tall.max(1)));
        }
    }

    impl BinImpl for Around {}
    impl WindowImpl for Around {}
}

glib::wrapper! {
    pub struct Around(ObjectSubclass<own::Around>) @extends gtk::Window, gtk::Bin, gtk::Container, gtk::Widget;
}

impl Around {
    pub fn new() -> Self {
        // The page is drawn in a picture of ours. What GTK puts under it, and the second picture that it draws all in
        // first, are seen by nobody, and took as long as the rest.
        let around: Self = glib::Object::new();
        around.set_app_paintable(true);
        around.set_property("double-buffered", false);
        around
    }

    /// Shows it, in this size. Nothing is drawn before.
    pub fn shows(&self, [wide, tall]: [u32; 2]) {
        self.set_default_size(wide.max(1) as i32, tall.max(1) as i32);
        if self.is_visible() {
            self.check_resize();
        }
        self.show_all();
    }
}
