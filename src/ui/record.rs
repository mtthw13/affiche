//! Maintainer-only native recording. This process never starts the window model,
//! Dock watcher, clipboard, or input taps. Only its own panel may be captured.
use super::*;
use objc2_app_kit::{NSApplication, NSBitmapImageFileType, NSBitmapImageRep};
use objc2_foundation::{NSDate, NSRunLoop};
use std::{path::PathBuf, sync::Arc, time::Duration};

pub fn run() {
    let mtm = MainThreadMarker::new().expect("Run on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.finishLaunching();
    let mut panel = Panel::new(mtm, Kind::Dock);
    panel.panel.setIgnoresMouseEvents(true);
    let item = NSRect::new(NSPoint::new(550., 10.), NSSize::new(50., 50.));
    let out = PathBuf::from(std::env::args_os().nth(2).expect("Output directory"));
    let path = out.join("Trip plans");
    std::fs::create_dir(&path).unwrap();
    let files = [
        "Weekend itinerary.rtf",
        "Budget.csv",
        "Photos",
        "Packing list.txt",
        "Hotel booking.pdf",
        "Walking routes.gpx",
        "Train tickets.pdf",
    ];
    for (i, name) in files.iter().enumerate() {
        let f = path.join(name);
        if *name == "Photos" {
            std::fs::create_dir(f).unwrap();
        } else {
            std::fs::File::create_new(f).unwrap();
        }
        let file = std::fs::File::open(path.join(name)).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(i as u64 * 86400 + 3600))
            .unwrap();
    }
    let entries = crate::folder::read(&path).unwrap();
    assert_eq!(entries.len(), files.len());
    for (entry, name) in entries.iter().zip(files) {
        assert_eq!(entry.path, path.join(name));
    }
    let mut folder = crate::folder::Folder {
        path,
        entries: Some(Arc::new(Ok(entries))),
        ..Default::default()
    };
    for n in 8..66 {
        let end = NSDate::dateWithTimeIntervalSinceNow(1. / 12.);
        if n == 29 {
            folder.by_name = true;
        }
        if n == 45 {
            folder.reverse = true;
        }
        if matches!(n, 8 | 29 | 45) {
            panel.show_folder(&folder, item);
        }
        NSRunLoop::mainRunLoop().runUntilDate(&end);
        let id = panel.panel.windowNumber();
        assert!(panel.is_visible() && id > 0);
        let img = crate::skylight::capture_window(id as u32).expect("Sample panel unavailable");
        let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &img);
        // SAFETY: PNG accepts an empty properties dictionary.
        let data =
            unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }
                .unwrap();
        let file = out.join(format!("{n:03}.png"));
        assert!(data.writeToFile_atomically(&NSString::from_str(file.to_str().unwrap()), true));
    }
    panel.hide();
}
