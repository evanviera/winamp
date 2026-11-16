use muda::{ContextMenu, Menu, MenuItem, PredefinedMenuItem};
use objc2::{
    ffi,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Imp, Sel},
    sel, MainThreadMarker,
};
use objc2_app_kit::{NSApplication, NSMenu};
use std::{cell::OnceCell, error::Error, mem, ptr};

thread_local! {
    static DOCK_MENU: OnceCell<Menu> = const { OnceCell::new() };
}

extern "C" fn application_dock_menu(_: &AnyObject, _: Sel, _: &NSApplication) -> *mut NSMenu {
    DOCK_MENU.with(|menu| {
        menu.get()
            .map_or(ptr::null_mut(), |menu| menu.ns_menu().cast())
    })
}

pub(crate) fn install() -> Result<(), Box<dyn Error>> {
    let marker = MainThreadMarker::new().ok_or("Dock menu must be installed on the main thread")?;
    let app = NSApplication::sharedApplication(marker);
    let delegate = app
        .delegate()
        .ok_or("macOS application delegate is unavailable")?;
    let menu = Menu::with_items(&[
        &MenuItem::with_id("toggle", "Play / Pause", true, None),
        &MenuItem::with_id("previous", "Previous Track", true, None),
        &MenuItem::with_id("next", "Next Track", true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("player", "Show Player", true, None),
        &MenuItem::with_id("library", "YouTube Music Library", true, None),
        &MenuItem::with_id("queue", "Toggle Queue", true, None),
    ])?;
    DOCK_MENU.with(|slot| {
        let _ = slot.set(menu);
    });

    // Tao owns the delegate. Add the one optional AppKit delegate method for
    // the Dock menu, leaving the rest of the delegate and its lifecycle intact.
    let delegate = Retained::as_ptr(&delegate).cast::<AnyObject>();
    let class = unsafe { ffi::object_getClass(delegate) } as *mut AnyClass;
    let implementation = unsafe {
        mem::transmute::<extern "C" fn(&AnyObject, Sel, &NSApplication) -> *mut NSMenu, Imp>(
            application_dock_menu,
        )
    };
    unsafe {
        ffi::class_addMethod(
            class,
            sel!(applicationDockMenu:),
            implementation,
            c"@@:@".as_ptr(),
        );
    }
    Ok(())
}
