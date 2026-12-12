use objc2::{
    class, msg_send,
    rc::{Allocated, Retained},
    runtime::AnyObject,
};
use objc2_foundation::{NSString, NSURL};
use std::path::Path;

#[link(name = "PDFKit", kind = "framework")]
unsafe extern "C" {}

pub(super) fn text(path: &Path) -> Option<String> {
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
        let document: Option<Retained<AnyObject>> = unsafe {
            let allocated: Allocated<AnyObject> = msg_send![class!(PDFDocument), alloc];
            msg_send![allocated, initWithURL: &*url]
        };
        let document = document?;
        let text: Option<Retained<NSString>> = unsafe { msg_send![&*document, string] };
        text.map(|text| text.to_string())
    })
}
