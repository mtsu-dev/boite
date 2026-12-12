//! Local notifications use the running Boite bundle's identity.
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{define_class, msg_send, ClassType};
use objc2_foundation::{
    ns_string, NSBundle, NSError, NSObject, NSObjectProtocol, NSString, NSUUID,
};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use std::cell::OnceCell;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "BoiteNotificationCenterDelegate"]
    struct NotificationDelegate;

    unsafe impl NSObjectProtocol for NotificationDelegate {}

    unsafe impl UNUserNotificationCenterDelegate for NotificationDelegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            // The UI can request a toast while Boite is focused, for example
            // when an agent in another thread needs the user's input.
            completion
                .call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List,));
        }
    }
);

thread_local! {
    // The center's delegate reference is weak. Keep it alive on the app thread.
    static DELEGATE: OnceCell<Retained<NotificationDelegate>> = const { OnceCell::new() };
}

pub(crate) fn setup() {
    let bundle = NSBundle::mainBundle();
    let is_app = bundle
        .bundleURL()
        .pathExtension()
        .is_some_and(|ext| *ext == *ns_string!("app"));
    // `tauri dev` can embed a bundle identifier in a bare executable. The
    // notification center needs the installed app bundle registered by macOS.
    if !is_app || bundle.bundleIdentifier().is_none() {
        return;
    }
    DELEGATE.with(|delegate| {
        let delegate =
            delegate.get_or_init(|| unsafe { msg_send![NotificationDelegate::class(), new] });
        UNUserNotificationCenter::currentNotificationCenter()
            .setDelegate(Some(ProtocolObject::from_ref(&**delegate)));
    });
}

pub(crate) fn notify(title: String, body: String) {
    if !DELEGATE.with(|delegate| delegate.get().is_some()) {
        return;
    }
    // macOS prompts on the first request and returns its current decision on
    // subsequent ones. A denial leaves the in-app preference intact.
    let authorized = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        if let Some(error) = unsafe { error.as_ref() } {
            log_error("authorization", error);
        } else if granted.as_bool() {
            post(&title, &body);
        }
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert,
            &authorized,
        );
}

fn post(title: &str, body: &str) {
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(title));
    content.setBody(&NSString::from_str(body));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSUUID::new().UUIDString(),
        &content,
        None,
    );
    let posted = RcBlock::new(|error: *mut NSError| {
        if let Some(error) = unsafe { error.as_ref() } {
            log_error("delivery", error);
        }
    });
    UNUserNotificationCenter::currentNotificationCenter()
        .addNotificationRequest_withCompletionHandler(&request, Some(&posted));
}

fn log_error(operation: &str, error: &NSError) {
    crate::shell_log::warn(
        "notification",
        "shell.notification.failed",
        format!("macOS notification {operation} failed"),
        serde_json::json!({ "domain": error.domain().to_string(), "code": error.code() }),
    );
}
