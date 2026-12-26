/// What a macOS launch should do with the result of installing the native Quit
/// handler.
///
/// Dock and Finder launches deliver the open Apple Event before GPUI has
/// replaced `NSApp.delegate` with `GPUIApplicationDelegate` (issue #70). The
/// install then fails, and treating that as fatal exits the process with code
/// 0 before any window opens. A missing handler only means a later Quit skips
/// the recording-cleanup gate, so the launch continues and the error is kept
/// for the log.
#[derive(Debug, PartialEq, Eq)]
pub enum NativeQuitLaunch<T> {
    Installed(T),
    Continue(String),
}

pub fn native_quit_launch<T>(installed: Result<T, String>) -> NativeQuitLaunch<T> {
    match installed {
        Ok(requests) => NativeQuitLaunch::Installed(requests),
        Err(error) => NativeQuitLaunch::Continue(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_delegate_that_is_not_ready_does_not_abort_launch() {
        assert_eq!(
            native_quit_launch::<()>(Err("delegate not ready".into())),
            NativeQuitLaunch::Continue("delegate not ready".into())
        );
    }

    #[test]
    fn an_installed_handler_keeps_its_receiver() {
        assert_eq!(
            native_quit_launch(Ok("receiver")),
            NativeQuitLaunch::Installed("receiver")
        );
    }
}
