//! [INPUT]: 更新清单、更新包、选区窗口与录制准备状态。
//! [OUTPUT]: 录制准备期间延后自动提示和安装重启。
//! [POS]: 保存工程后将 macOS 更新交给独立安装进程。
//! [PROTOCOL]: Update this header on change, then check AGENTS.md

use std::{path::PathBuf, time::Duration};

use futures_util::future::{Either, select};
use gpui::{App, Global};
use semver::Version;

use crate::{
    app_windows::{self, AppWindows},
    i18n::tr,
    installer::{self, ArtifactKind, Release},
    session::RecordingSession,
    store::{GeneralSettings, UpdateDownloadPolicy},
};

const FIRST_CHECK_DELAY: Duration = Duration::from_secs(10);
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const BUSY_RETRY_DELAY: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    Available {
        version: Version,
    },
    Downloading {
        version: Version,
        fraction: Option<f32>,
    },
    Ready {
        version: Version,
    },
    Installing {
        version: Version,
    },
    /// On disk and waiting only for the restart, which work started while the
    /// installer waited on an administrator prompt holds back.
    #[cfg(any(not(target_os = "macos"), test))]
    Installed {
        version: Version,
        executable: PathBuf,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PendingUpdateRequests {
    manual: bool,
}

impl PendingUpdateRequests {
    fn request_manual(&mut self, manual_in_flight: bool) -> bool {
        if self.manual || manual_in_flight {
            return false;
        }

        self.manual = true;
        true
    }
}

struct StagedUpdate {
    kind: ArtifactKind,
    package: PathBuf,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct UpdateSnapshot {
    pub(crate) status: UpdateStatus,
    pub(crate) release: Option<Release>,
    pub(crate) downloaded_bytes: u64,
    pub(crate) total_bytes: Option<u64>,
    pub(crate) install_on_quit: bool,
    pub(crate) last_error: Option<String>,
}

struct UpdateScheduler {
    wake: flume::Sender<()>,
    pending: PendingUpdateRequests,
    manual_in_flight: bool,
    status: UpdateStatus,
    download_policy: UpdateDownloadPolicy,
    staged: Option<StagedUpdate>,
    download: Option<gpui::Task<()>>,
    download_epoch: u64,
    active_release: Option<Release>,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    install_on_quit: bool,
    last_error: Option<String>,
}

impl Global for UpdateScheduler {}

/// A prerelease build moves onto the release it led up to, even when that
/// release sorts lower (0.3.0-beta.2 → 0.2.9).
fn qualifies(current: &Version, remote: &Version) -> bool {
    remote > current || (!current.pre.is_empty() && remote.pre.is_empty() && remote != current)
}

fn holds_scheduled_prompt(manual: bool, busy: bool) -> bool {
    !manual && busy
}

/// A manual check queued while an automatic prompt waits replaces it, so it
/// does not have to wait for the work in flight to finish.
fn supersedes_held_prompt(pending: &PendingUpdateRequests) -> bool {
    pending.manual
}

fn current_version() -> Result<Version, String> {
    Version::parse(env!("CARGO_PKG_VERSION")).map_err(|error| error.to_string())
}

async fn available_release() -> Result<Option<Release>, String> {
    let current = current_version()?;
    installer::fetch_release()
        .await
        .map(|candidate| candidate.filter(|remote| qualifies(&current, &remote.version)))
}

fn capture_blocks_update(picking: bool, preparing: bool, recording: bool) -> bool {
    picking || preparing || recording
}

pub(crate) fn work_in_flight(cx: &mut App) -> bool {
    let windows = cx.try_global::<AppWindows>();
    let picking = windows.is_some_and(|windows| !windows.overlays.is_empty());
    let preparing = app_windows::clean_capture_pending(cx)
        || windows.is_some_and(|windows| {
            windows
                .main
                .read(cx)
                .is_ok_and(|view| view.is_preparing_recording())
        });
    capture_blocks_update(
        picking,
        preparing,
        RecordingSession::recording_in_flight(cx),
    ) || crate::app_windows::export_in_flight(cx)
        || crate::import::imports_in_flight(cx)
        || crate::transcription::work_in_flight()
}

pub(crate) fn status(cx: &App) -> UpdateStatus {
    if cx.has_global::<UpdateScheduler>() {
        cx.global::<UpdateScheduler>().status.clone()
    } else {
        UpdateStatus::Idle
    }
}

pub(crate) fn snapshot(cx: &App) -> UpdateSnapshot {
    if cx.has_global::<UpdateScheduler>() {
        let scheduler = cx.global::<UpdateScheduler>();
        UpdateSnapshot {
            status: scheduler.status.clone(),
            release: scheduler.active_release.clone(),
            downloaded_bytes: scheduler.downloaded_bytes,
            total_bytes: scheduler.total_bytes,
            install_on_quit: scheduler.install_on_quit,
            last_error: scheduler.last_error.clone(),
        }
    } else {
        UpdateSnapshot::default()
    }
}

fn set_status(status: UpdateStatus, cx: &mut App) {
    let scheduler = cx.global_mut::<UpdateScheduler>();
    if scheduler.status == status {
        return;
    }
    scheduler.status = status;
    crate::app_windows::refresh_settings(cx);
    crate::app_windows::refresh_update_window(cx);
    crate::menus::refresh_update_menu(cx);
}

pub(crate) fn accept_available_update(cx: &mut App) {
    if !cx.has_global::<UpdateScheduler>() {
        return;
    }
    let (status, release) = {
        let scheduler = cx.global_mut::<UpdateScheduler>();
        scheduler.last_error = None;
        (scheduler.status.clone(), scheduler.active_release.clone())
    };
    if let UpdateStatus::Available { version } = status {
        if crate::store::skipped_update_version().as_deref() == Some(version.to_string().as_str()) {
            crate::store::set_skipped_update_version(None);
        }
        if let Some(release) = release {
            start_download(release, cx);
        } else {
            simulate_download(version, cx);
        }
    }
}

pub(crate) fn skip_available_version(cx: &mut App) {
    if !cx.has_global::<UpdateScheduler>() {
        return;
    }
    let version = match status(cx) {
        UpdateStatus::Available { version } => Some(version),
        _ => cx
            .global::<UpdateScheduler>()
            .active_release
            .as_ref()
            .map(|release| release.version.clone()),
    };
    if let Some(version) = version {
        crate::store::set_skipped_update_version(Some(&version.to_string()));
    }
    let scheduler = cx.global_mut::<UpdateScheduler>();
    scheduler.active_release = None;
    scheduler.last_error = None;
    scheduler.downloaded_bytes = 0;
    scheduler.total_bytes = None;
    scheduler.install_on_quit = false;
    set_status(UpdateStatus::Idle, cx);
    crate::app_windows::close_update_window(cx);
}

pub(crate) fn toggle_install_on_quit(cx: &mut App) {
    if !cx.has_global::<UpdateScheduler>() {
        return;
    }
    let scheduler = cx.global_mut::<UpdateScheduler>();
    scheduler.install_on_quit = !scheduler.install_on_quit;
    crate::app_windows::refresh_update_window(cx);
}

pub(crate) fn install_on_quit_if_ready(cx: &mut App) -> bool {
    if !cx.has_global::<UpdateScheduler>() {
        return false;
    }
    let (armed, version, staged) = {
        let scheduler = cx.global::<UpdateScheduler>();
        let version = match &scheduler.status {
            UpdateStatus::Ready { version } => Some(version.clone()),
            _ => None,
        };
        let staged = scheduler
            .staged
            .as_ref()
            .map(|staged| (staged.package.clone(), staged.kind));
        (scheduler.install_on_quit, version, staged)
    };
    if !armed || work_in_flight(cx) {
        return false;
    }
    let (Some(version), Some((package, kind))) = (version, staged) else {
        return false;
    };
    cx.global_mut::<UpdateScheduler>().install_on_quit = false;
    launch_update_for_exit(&package, kind, &version)
}

#[cfg(target_os = "macos")]
fn launch_update_for_exit(
    package: &std::path::Path,
    kind: ArtifactKind,
    version: &Version,
) -> bool {
    match installer::check_artifact_kind(package, kind)
        .and_then(|()| crate::macos_update::launch(package, version))
    {
        Ok(_) => {
            tracing::info!(%version, "launched macOS update installer on quit");
            true
        }
        Err(error) => {
            tracing::error!(%version, %error, "could not launch macOS update installer on quit");
            false
        }
    }
}

#[cfg(windows)]
fn launch_update_for_exit(
    package: &std::path::Path,
    kind: ArtifactKind,
    version: &Version,
) -> bool {
    match installer::check_artifact_kind(package, kind)
        .and_then(|()| installer::launch_installer(package, &["/P", "/R", "/UPDATE"]))
    {
        Ok(()) => {
            tracing::info!(%version, "launched Windows update installer on quit");
            true
        }
        Err(error) => {
            tracing::error!(%version, %error, "could not launch Windows update installer on quit");
            false
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn launch_update_for_exit(
    _package: &std::path::Path,
    _kind: ArtifactKind,
    _version: &Version,
) -> bool {
    false
}

pub(crate) fn check_manually(cx: &mut App) {
    if !cx.has_global::<UpdateScheduler>() {
        return;
    }

    match status(cx) {
        UpdateStatus::Available { .. }
        | UpdateStatus::Downloading { .. }
        | UpdateStatus::Installing { .. }
        | UpdateStatus::Ready { .. } => {
            crate::app_windows::open_update_window(cx);
            return;
        }
        #[cfg(any(not(target_os = "macos"), test))]
        UpdateStatus::Installed { .. } => {
            crate::app_windows::open_update_window(cx);
            return;
        }
        UpdateStatus::Idle | UpdateStatus::Checking => {}
    }

    let scheduler = cx.global_mut::<UpdateScheduler>();
    if !scheduler.pending.request_manual(scheduler.manual_in_flight) {
        return;
    }

    let _ = scheduler.wake.try_send(());
}

fn finish_manual_check(cx: &mut App, manual: bool) {
    if manual {
        cx.global_mut::<UpdateScheduler>().manual_in_flight = false;
    }
}

fn busy_alert(cx: &mut App) {
    cx.spawn(async move |_| {
        crate::platform::activate_app();
        crate::platform::alert_dialog(tr::dialog::update::busy_title(), tr::dialog::update::busy());
    })
    .detach();
}

/// `CAP_GPUI_UPDATE_SIMULATION_VERSION=<version>` (debug builds only): skip
/// the network check, announce a newer version, play a fake download, then
/// stop at Ready without installing anything.
#[cfg(debug_assertions)]
fn harness_update_version() -> Option<Version> {
    let value = std::env::var("CAP_GPUI_UPDATE_SIMULATION_VERSION").ok()?;
    let version = Version::parse(&value).ok()?;
    if current_version().is_ok_and(|current| version > current) {
        Some(version)
    } else {
        tracing::warn!(
            version = %version,
            "CAP_GPUI_UPDATE_SIMULATION_VERSION must be newer than the running version"
        );
        None
    }
}

#[cfg(debug_assertions)]
fn simulate_update(version: Version, cx: &mut App) {
    tracing::info!(%version, "CAP_GPUI_UPDATE_SIMULATION_VERSION: available");
    set_status(
        UpdateStatus::Available {
            version: version.clone(),
        },
        cx,
    );
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(400))
            .await;
        cx.update(crate::menus::reapply_update_row);
    })
    .detach();

    if GeneralSettings::load().update_download_policy != UpdateDownloadPolicy::Auto {
        tracing::info!("CAP_GPUI_UPDATE_SIMULATION_VERSION: manual policy, waiting");
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(3)).await;
        cx.update(|cx| simulate_download(version, cx));
    })
    .detach();
}

#[cfg(debug_assertions)]
fn simulate_download(version: Version, cx: &mut App) {
    if !matches!(status(cx), UpdateStatus::Available { .. }) {
        return;
    }
    tracing::info!(%version, "CAP_GPUI_UPDATE_SIMULATION_VERSION: downloading");
    set_status(
        UpdateStatus::Downloading {
            version: version.clone(),
            fraction: Some(0.0),
        },
        cx,
    );
    cx.spawn(async move |cx| {
        for step in 1..=10u8 {
            cx.background_executor()
                .timer(Duration::from_millis(800))
                .await;
            cx.update(|cx| {
                set_status(
                    UpdateStatus::Downloading {
                        version: version.clone(),
                        fraction: Some(step as f32 / 10.0),
                    },
                    cx,
                );
            });
        }
        cx.update(|cx| {
            tracing::info!(%version, "CAP_GPUI_UPDATE_SIMULATION_VERSION: ready");
            set_status(UpdateStatus::Ready { version }, cx);
        });
    })
    .detach();
}

#[cfg(not(debug_assertions))]
fn simulate_download(_version: Version, _cx: &mut App) {}

pub(crate) fn schedule_startup_check(cx: &mut App) {
    let (wake, requests) = flume::bounded(1);
    cx.set_global(UpdateScheduler {
        wake,
        pending: PendingUpdateRequests::default(),
        manual_in_flight: false,
        status: UpdateStatus::Idle,
        download_policy: GeneralSettings::load().update_download_policy,
        staged: None,
        download: None,
        download_epoch: 0,
        active_release: None,
        downloaded_bytes: 0,
        total_bytes: None,
        install_on_quit: false,
        last_error: None,
    });

    #[cfg(debug_assertions)]
    if let Some(version) = harness_update_version() {
        simulate_update(version, cx);
        return;
    }
    #[cfg(not(debug_assertions))]
    if std::env::var_os("CAP_GPUI_UPDATE_SIMULATION_VERSION").is_some() {
        tracing::warn!("CAP_GPUI_UPDATE_SIMULATION_VERSION is ignored in release builds");
    }

    let automatic = installer::updates_configured() && !cfg!(debug_assertions);
    if !installer::updates_configured() {
        tracing::info!("this build has no update signing key; automatic update checks are off");
    }

    cx.spawn(async move |cx| {
        let mut policy = cx.update(|cx| cx.global::<UpdateScheduler>().download_policy);
        let mut delay = if policy == UpdateDownloadPolicy::Never {
            None
        } else {
            automatic.then_some(FIRST_CHECK_DELAY)
        };
        let mut ignored_version: Option<Version> = None;

        loop {
            let signaled = match delay {
                Some(delay) => {
                    let timer = cx.background_executor().timer(delay);
                    let request = requests.recv_async();
                    futures_util::pin_mut!(timer, request);
                    match select(timer, request).await {
                        Either::Left(_) => false,
                        Either::Right((Ok(()), _)) => true,
                        Either::Right((Err(_), _)) => return,
                    }
                }
                None => {
                    if requests.recv_async().await.is_err() {
                        return;
                    }
                    true
                }
            };

            let request = cx.update(|cx| {
                let scheduler = cx.global_mut::<UpdateScheduler>();
                std::mem::take(&mut scheduler.pending)
            });

            let policy_now = cx.update(|cx| cx.global::<UpdateScheduler>().download_policy);
            if policy_now != policy {
                let was_never = policy == UpdateDownloadPolicy::Never;
                policy = policy_now;
                // Moving between Ask first and Auto keeps the schedule, so a
                // switch before the first check does not cancel it.
                if policy == UpdateDownloadPolicy::Never {
                    delay = None;
                } else if was_never && automatic {
                    delay = Some(FIRST_CHECK_DELAY);
                }
            }

            if signaled && request == PendingUpdateRequests::default() {
                continue;
            }

            let manual = request.manual;
            if policy == UpdateDownloadPolicy::Never && !manual {
                delay = None;
                continue;
            }
            if !automatic && !manual {
                delay = None;
                continue;
            }

            if manual {
                cx.update(|cx| cx.global_mut::<UpdateScheduler>().manual_in_flight = true);
            }

            delay = automatic.then_some(CHECK_INTERVAL);

            if cx.update(|cx| status(cx) != UpdateStatus::Idle) {
                cx.update(|cx| finish_manual_check(cx, manual));
                continue;
            }

            cx.update(|cx| set_status(UpdateStatus::Checking, cx));

            let result = match cx
                .update(|cx| gpui_tokio::Tokio::spawn(cx, available_release()))
                .await
            {
                Ok(result) => result,
                Err(error) => Err(error.to_string()),
            };

            let superseded =
                cx.update(|cx| !manual && cx.global::<UpdateScheduler>().pending.manual);
            if superseded {
                cx.update(|cx| set_status(UpdateStatus::Idle, cx));
                continue;
            }

            let release = match result {
                Ok(Some(release)) => release,
                Ok(None) => {
                    cx.update(|cx| set_status(UpdateStatus::Idle, cx));
                    if manual {
                        crate::platform::activate_app();
                        crate::platform::alert_dialog(
                            tr::dialog::update::no_update_title(),
                            tr::dialog::update::no_update(),
                        );
                        cx.update(|cx| finish_manual_check(cx, true));
                    }
                    continue;
                }
                Err(error) => {
                    cx.update(|cx| set_status(UpdateStatus::Idle, cx));
                    tracing::warn!("update check failed: {error}");
                    if manual {
                        crate::platform::activate_app();
                        crate::platform::alert_dialog(
                            tr::dialog::update::title(),
                            &tr::dialog::update::check_failed(error),
                        );
                        cx.update(|cx| finish_manual_check(cx, true));
                    }
                    continue;
                }
            };

            if !manual
                && (ignored_version.as_ref() == Some(&release.version)
                    || crate::store::skipped_update_version().as_deref()
                        == Some(release.version.to_string().as_str()))
            {
                cx.update(|cx| set_status(UpdateStatus::Idle, cx));
                continue;
            }

            let mut superseded = false;
            if holds_scheduled_prompt(manual, cx.update(work_in_flight)) {
                // Leave the menu's Check for Update row usable for the length
                // of a recording; a manual check replaces the held prompt.
                cx.update(|cx| set_status(UpdateStatus::Idle, cx));
            }
            while holds_scheduled_prompt(manual, cx.update(work_in_flight)) {
                let timer = cx.background_executor().timer(BUSY_RETRY_DELAY);
                let request = requests.recv_async();
                futures_util::pin_mut!(timer, request);
                if let Either::Right((Err(_), _)) = select(timer, request).await {
                    return;
                }
                superseded =
                    cx.update(|cx| supersedes_held_prompt(&cx.global::<UpdateScheduler>().pending));
                if superseded {
                    break;
                }
            }
            if superseded {
                // Run the queued manual check straight away.
                cx.update(|cx| set_status(UpdateStatus::Idle, cx));
                delay = Some(Duration::ZERO);
                continue;
            }

            let policy = cx.update(|cx| cx.global::<UpdateScheduler>().download_policy);
            if policy == UpdateDownloadPolicy::Never && !manual {
                cx.update(|cx| set_status(UpdateStatus::Idle, cx));
                delay = None;
                continue;
            }
            if policy == UpdateDownloadPolicy::Auto {
                cx.update(|cx| {
                    let scheduler = cx.global_mut::<UpdateScheduler>();
                    scheduler.active_release = Some(release.clone());
                    scheduler.last_error = None;
                    finish_manual_check(cx, manual);
                    start_download(release, cx);
                    if manual {
                        crate::app_windows::open_update_window(cx);
                    }
                });
                continue;
            }

            cx.update(|cx| {
                let scheduler = cx.global_mut::<UpdateScheduler>();
                scheduler.active_release = Some(release.clone());
                scheduler.last_error = None;
                scheduler.downloaded_bytes = 0;
                scheduler.total_bytes = None;
                set_status(
                    UpdateStatus::Available {
                        version: release.version.clone(),
                    },
                    cx,
                );
                finish_manual_check(cx, manual);
                crate::platform::activate_app();
                crate::app_windows::open_update_window(cx);
            });
            ignored_version = Some(release.version);
        }
    })
    .detach();
}

pub(crate) fn update_download_policy_changed(policy: UpdateDownloadPolicy, cx: &mut App) {
    if !cx.has_global::<UpdateScheduler>() {
        return;
    }
    cx.global_mut::<UpdateScheduler>().download_policy = policy;
    let _ = cx.global::<UpdateScheduler>().wake.try_send(());
}

fn start_download(release: Release, cx: &mut App) {
    let kind = match installer::update_platform()
        .and_then(|platform| ArtifactKind::for_platform(&platform))
    {
        Ok(kind) => kind,
        Err(error) => {
            update_failed(&error, cx);
            return;
        }
    };

    let version = release.version.clone();
    {
        let scheduler = cx.global_mut::<UpdateScheduler>();
        scheduler.active_release = Some(release.clone());
        scheduler.downloaded_bytes = 0;
        scheduler.total_bytes = None;
        scheduler.last_error = None;
    }
    set_status(
        UpdateStatus::Downloading {
            version: version.clone(),
            fraction: None,
        },
        cx,
    );
    let download_epoch = cx.global::<UpdateScheduler>().download_epoch;

    let (progress_sender, progress) = flume::bounded::<(u64, Option<u64>)>(1);
    let download = gpui_tokio::Tokio::spawn(cx, async move {
        let mut reported = None::<(u16, u64)>;
        installer::download(kind, &release, move |done, total| {
            let fraction = total
                .filter(|total| *total > 0)
                .map(|total| (done as f64 / total as f64).clamp(0., 1.) as f32);
            let step = (
                fraction.map_or(0, |fraction| (fraction * 100.) as u16),
                done / (256 * 1024),
            );
            if Some(step) != reported {
                reported = Some(step);
                let _ = progress_sender.try_send((done, total));
            }
        })
        .await
    });

    let task = cx.spawn(async move |cx| {
        let progress_version = version.clone();
        let progress_epoch = download_epoch;
        let progress_updates = cx.spawn(async move |cx| {
            while let Ok((done, total)) = progress.recv_async().await {
                cx.update(|cx| {
                    if cx.global::<UpdateScheduler>().download_epoch != progress_epoch {
                        return;
                    }
                    let fraction = total
                        .filter(|total| *total > 0)
                        .map(|total| (done as f64 / total as f64).clamp(0., 1.) as f32);
                    {
                        let scheduler = cx.global_mut::<UpdateScheduler>();
                        scheduler.downloaded_bytes = done;
                        scheduler.total_bytes = total;
                    }
                    set_status(
                        UpdateStatus::Downloading {
                            version: progress_version.clone(),
                            fraction,
                        },
                        cx,
                    );
                    crate::app_windows::refresh_update_window(cx);
                });
            }
        });

        let result = match download.await {
            Ok(result) => result,
            Err(error) => Err(error.to_string()),
        };
        drop(progress_updates);

        cx.update(|cx| {
            if cx.global::<UpdateScheduler>().download_epoch != download_epoch {
                return;
            }
            cx.global_mut::<UpdateScheduler>().download = None;
            match result {
                Ok(package) => {
                    tracing::info!(%version, path = %package.display(), "update downloaded and verified");
                    let scheduler = cx.global_mut::<UpdateScheduler>();
                    scheduler.staged = Some(StagedUpdate { kind, package });
                    scheduler.last_error = None;
                    set_status(UpdateStatus::Ready { version }, cx);
                    prompt_restart(cx);
                }
                Err(error) => {
                    tracing::warn!(%version, "update download failed: {error}");
                    let message = tr::dialog::update::download_failed(&version, error);
                    let scheduler = cx.global_mut::<UpdateScheduler>();
                    scheduler.last_error = Some(message);
                    set_status(UpdateStatus::Available { version }, cx);
                    if !work_in_flight(cx) {
                        crate::platform::activate_app();
                        app_windows::open_update_window(cx);
                    }
                }
            }
        });
    });
    cx.global_mut::<UpdateScheduler>().download = Some(task);
}

fn update_failed(message: &str, cx: &mut App) {
    set_status(UpdateStatus::Idle, cx);
    let message = tr::dialog::update::failed(message);
    cx.spawn(async move |_| {
        crate::platform::activate_app();
        crate::platform::alert_dialog(tr::dialog::update::title(), &message);
    })
    .detach();
}

fn prompt_restart(cx: &mut App) {
    if cx.has_global::<UpdateScheduler>() && cx.global::<UpdateScheduler>().install_on_quit {
        return;
    }
    let version = match status(cx) {
        UpdateStatus::Ready { version } => version,
        #[cfg(any(not(target_os = "macos"), test))]
        UpdateStatus::Installed { version, .. } => version,
        _ => return,
    };
    if work_in_flight(cx) {
        tracing::info!(%version, "update ready; waiting for in-flight work before prompting");
        cx.spawn(async move |cx| {
            cx.background_executor().timer(BUSY_RETRY_DELAY).await;
            cx.update(prompt_restart);
        })
        .detach();
        return;
    }

    crate::platform::activate_app();
    crate::app_windows::open_update_window(cx);
}

pub(crate) fn install_and_relaunch(cx: &mut App) {
    if !cx.has_global::<UpdateScheduler>() {
        return;
    }
    let status = status(cx);
    let ready = match status {
        UpdateStatus::Ready { .. } => true,
        #[cfg(any(not(target_os = "macos"), test))]
        UpdateStatus::Installed { .. } => true,
        _ => false,
    };
    if !ready {
        return;
    }
    if work_in_flight(cx) {
        busy_alert(cx);
        return;
    }
    if let Err(error) = crate::app_windows::flush_pending_editor_saves(cx) {
        cx.spawn(async move |_| {
            crate::platform::alert_dialog(tr::dialog::quit::still_open(), &error);
        })
        .detach();
        return;
    }
    let version = match status {
        #[cfg(any(not(target_os = "macos"), test))]
        UpdateStatus::Installed {
            version,
            executable,
        } => {
            relaunch_into(&version, &executable, cx);
            return;
        }
        UpdateStatus::Ready { version } => version,
        _ => return,
    };
    let Some((package, kind)) = cx
        .global::<UpdateScheduler>()
        .staged
        .as_ref()
        .map(|staged| (staged.package.clone(), staged.kind))
    else {
        return;
    };

    set_status(
        UpdateStatus::Installing {
            version: version.clone(),
        },
        cx,
    );
    start_install(package, kind, version, cx);
}

#[cfg(target_os = "macos")]
fn start_install(package: PathBuf, kind: ArtifactKind, version: Version, cx: &mut App) {
    let worker = installer::check_artifact_kind(&package, kind)
        .and_then(|()| crate::macos_update::launch(&package, &version));
    let mut worker = match worker {
        Ok(worker) => worker,
        Err(error) => {
            set_status(
                UpdateStatus::Ready {
                    version: version.clone(),
                },
                cx,
            );
            tracing::error!(%version, %error, "could not launch the macOS update installer");
            cx.spawn(async move |_| {
                crate::platform::alert_dialog(
                    tr::dialog::update::title(),
                    &tr::dialog::update::install_failed(&version, error),
                );
            })
            .detach();
            return;
        }
    };
    crate::menus::quit(cx);
    cx.spawn(async move |cx| {
        let status = loop {
            match worker.try_wait() {
                Ok(None) => {
                    cx.background_executor()
                        .timer(Duration::from_millis(250))
                        .await
                }
                other => break other,
            }
        };
        cx.update(|cx| {
            crate::menus::cancel_update_exit(cx);
            set_status(
                UpdateStatus::Ready {
                    version: version.clone(),
                },
                cx,
            );
            tracing::warn!(
                ?status,
                "macOS update installer returned while Capwise is still running"
            );
            let detail = if status.ok().flatten().and_then(|status| status.code())
                == Some(i32::from(crate::macos_update::TIMED_OUT))
            {
                tr::dialog::update::exit_timed_out().to_string()
            } else {
                tr::dialog::update::ready(&version)
            };
            cx.spawn(async move |_| {
                crate::platform::alert_dialog(tr::dialog::update::title(), &detail);
            })
            .detach();
        });
    })
    .detach();
}

#[cfg(not(target_os = "macos"))]
fn start_install(package: PathBuf, kind: ArtifactKind, version: Version, cx: &mut App) {
    cx.spawn(async move |cx| {
        let applied = cx
            .background_executor()
            .spawn(async move { apply(&package, kind) })
            .await;
        cx.update(|cx| match applied {
            Ok(Some(executable)) => restart_after_install(version, executable, cx),
            Ok(None) => {
                tracing::info!(%version, "update installer started; quitting");
                crate::menus::quit(cx);
            }
            Err(error) => {
                tracing::error!(%version, "update install failed: {error}");
                cx.global_mut::<UpdateScheduler>().staged = None;
                update_failed(&tr::dialog::update::install_failed(&version, error), cx);
            }
        });
    })
    .detach();
}

/// The install can sit behind an administrator prompt for as long as the user
/// leaves it, so anything started meanwhile defers the restart to a prompt
/// that waits for Capwise to be idle.
#[cfg(not(target_os = "macos"))]
fn restart_after_install(version: Version, executable: PathBuf, cx: &mut App) {
    let deferred = if work_in_flight(cx) {
        tracing::info!(%version, "update installed; waiting for in-flight work before restarting");
        true
    } else if let Err(error) = crate::app_windows::flush_pending_editor_saves(cx) {
        tracing::warn!(%version, "update installed; editor changes are still unsaved: {error}");
        true
    } else {
        false
    };
    if deferred {
        set_status(
            UpdateStatus::Installed {
                version,
                executable,
            },
            cx,
        );
        prompt_restart(cx);
        return;
    }
    relaunch_into(&version, &executable, cx);
}

#[cfg(any(not(target_os = "macos"), test))]
fn relaunch_into(version: &Version, executable: &std::path::Path, cx: &mut App) {
    tracing::info!(%version, "update installed; relaunching");
    if let Err(error) = crate::permissions::relaunch_executable(executable, cx) {
        tracing::error!(%error, "could not relaunch after updating");
        crate::menus::quit(cx);
    }
}

#[cfg(not(target_os = "macos"))]
fn apply(package: &std::path::Path, kind: ArtifactKind) -> Result<Option<PathBuf>, String> {
    installer::check_artifact_kind(package, kind)?;
    apply_package(package, kind)
}

#[cfg(windows)]
fn apply_package(
    package: &std::path::Path,
    _kind: ArtifactKind,
) -> Result<Option<PathBuf>, String> {
    installer::launch_installer(package, &["/P", "/R", "/UPDATE"])?;
    Ok(None)
}

#[cfg(target_os = "linux")]
fn apply_package(package: &std::path::Path, kind: ArtifactKind) -> Result<Option<PathBuf>, String> {
    match kind {
        ArtifactKind::Deb => {
            let executable = std::env::current_exe().map_err(|error| error.to_string())?;
            let executable = without_deleted_suffix(&executable);
            installer::install_deb(package)?;
            Ok(Some(executable))
        }
        ArtifactKind::AppImage => {
            let image = std::env::var_os("APPIMAGE")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .ok_or_else(|| "This copy of Capwise isn't running from an AppImage".to_string())?;
            installer::install_appimage(package, &image)?;
            Ok(Some(image))
        }
        ArtifactKind::AppArchive | ArtifactKind::NsisInstaller => {
            Err("This package can't be installed on Linux".to_string())
        }
    }
}

#[cfg(any(target_os = "linux", test))]
fn without_deleted_suffix(executable: &std::path::Path) -> PathBuf {
    let path = executable.to_string_lossy();
    PathBuf::from(path.strip_suffix(" (deleted)").unwrap_or(&path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(value: &str) -> Version {
        Version::parse(value).unwrap()
    }

    #[test]
    fn only_scheduled_checks_wait_for_work_in_flight() {
        assert!(holds_scheduled_prompt(false, true));
        assert!(!holds_scheduled_prompt(false, false));
        assert!(!holds_scheduled_prompt(true, true));
        assert!(!holds_scheduled_prompt(true, false));
    }

    #[test]
    fn automatic_updates_wait_from_target_selection_through_recording() {
        for (picking, preparing, recording) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (true, false, true),
        ] {
            let busy = capture_blocks_update(picking, preparing, recording);
            assert!(holds_scheduled_prompt(false, busy));
            assert!(!holds_scheduled_prompt(true, busy));
        }
        assert!(!capture_blocks_update(false, false, false));
    }

    #[test]
    fn queued_manual_checks_replace_a_held_prompt() {
        assert!(!supersedes_held_prompt(&PendingUpdateRequests::default()));
        assert!(supersedes_held_prompt(&PendingUpdateRequests {
            manual: true
        }));
    }

    #[test]
    fn newer_releases_and_prerelease_graduations_qualify() {
        assert!(qualifies(&version("0.6.0"), &version("0.6.1")));
        assert!(qualifies(&version("0.6.1-beta.4"), &version("0.6.1")));
        assert!(qualifies(&version("0.6.1-beta.4"), &version("0.6.0")));
        assert!(!qualifies(&version("0.6.1"), &version("0.6.0")));
        assert!(!qualifies(&version("0.6.1"), &version("0.6.1")));
        assert!(qualifies(&version("0.6.1"), &version("0.6.2-beta.1")));
    }

    #[test]
    fn checks_run_soon_after_launch_and_then_a_few_times_a_day() {
        assert_eq!(FIRST_CHECK_DELAY, Duration::from_secs(10));
        assert_eq!(CHECK_INTERVAL, Duration::from_secs(6 * 60 * 60));
    }

    #[test]
    fn manual_checks_coalesce_while_pending_or_running() {
        let mut requests = PendingUpdateRequests::default();

        assert!(requests.request_manual(false));
        assert!(!requests.request_manual(false));

        requests.manual = false;
        assert!(!requests.request_manual(true));
        assert!(requests.request_manual(false));
    }

    #[test]
    fn recording_exports_and_uploads_remain_update_blockers_until_finished() {
        use crate::editor_export::ExportPhase;

        for phase in [
            ExportPhase::Starting,
            ExportPhase::Rendering,
            ExportPhase::Copying,
            ExportPhase::Uploading,
        ] {
            assert!(phase.is_busy());
        }

        for phase in [ExportPhase::Idle, ExportPhase::Done, ExportPhase::Failed] {
            assert!(!phase.is_busy());
        }
    }

    #[test]
    fn deb_relaunch_targets_the_installed_path_even_after_replacement() {
        assert_eq!(
            without_deleted_suffix(std::path::Path::new("/usr/bin/Cap (deleted)")),
            PathBuf::from("/usr/bin/Cap")
        );
        assert_eq!(
            without_deleted_suffix(std::path::Path::new("/usr/bin/Cap")),
            PathBuf::from("/usr/bin/Cap")
        );
    }
}
