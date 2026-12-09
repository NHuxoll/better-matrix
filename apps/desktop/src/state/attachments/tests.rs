use super::*;
use crate::platform::Shell;
use crate::state::Settings;
use matrix_core::{DetachedCommands, EngineHandle, Event, MediaRef};

fn state() -> (State, DetachedCommands) {
    let (engine, commands) = EngineHandle::detached();
    (State::new(engine, Shell::headless(), Settings::fixed_english()), commands)
}

fn image() -> Attachment {
    Attachment {
        kind: AttachmentKind::Image,
        name: "photo.png".into(),
        size: None,
        media: Some(MediaRef::opaque("original")),
        thumbnail: Some(MediaRef::opaque("thumbnail")),
        dimensions: None,
        audio: None,
        sticker: false,
    }
}

#[test]
fn copying_an_image_should_fetch_the_original_with_its_own_account() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@ada:example.org");
    s.act_on_attachment(account.clone(), &image(), AttachmentAction::CopyImage, &mut rune::Tx::default());
    assert!(matches!(commands.try_next(), Some((_, Command::FetchMedia {
        account: requested, media, size: MediaSize::Original,
    })) if requested == account && Some(&media) == image().media.as_ref()));
}

#[test]
fn opening_a_file_should_download_it_before_asking_the_os_to_open_it() {
    let (mut s, mut commands) = state();
    let account = AccountId::new("@ada:example.org");
    s.act_on_attachment(account.clone(), &image(), AttachmentAction::Open, &mut rune::Tx::default());
    let (request, command) = commands.try_next().unwrap();
    let Command::SaveMedia { account: requested, media, path } = command else { panic!("download original") };
    assert_eq!(requested, account);
    assert_eq!(Some(media), image().media);
    assert_eq!(s.pending.get(&request), Some(&Purpose::OpenFile(path)));
}

#[test]
fn a_failed_image_copy_should_show_a_notice() {
    let (mut s, mut commands) = state();
    s.act_on_attachment(
        AccountId::new("@ada:example.org"),
        &image(),
        AttachmentAction::CopyImage,
        &mut rune::Tx::default(),
    );
    let (request, _) = commands.try_next().unwrap();
    s.apply(Event::Finished { request, result: Err("offline".into()) }, &mut rune::Tx::default());
    assert!(s.notice.as_deref().is_some_and(|notice| notice.contains("offline")));
}

#[test]
fn a_missing_file_should_not_start_an_attachment_action() {
    let (mut s, mut commands) = state();
    let file = Attachment { media: None, ..image() };
    for action in [AttachmentAction::CopyImage, AttachmentAction::Open, AttachmentAction::Download] {
        s.act_on_attachment(AccountId::new("@ada:example.org"), &file, action, &mut rune::Tx::default());
    }
    assert!(commands.try_next().is_none());
}

#[test]
fn opening_an_executable_attachment_should_not_launch_it_directly() {
    let (mut s, mut commands) = state();
    for name in [
        "invoice.pdf.exe",
        "SETUP.EXE ",
        "install.msi",
        "start.command",
        "script.sh",
        "link.lnk",
        "launcher.desktop",
        "program.AppImage",
        "unknown.bin",
    ] {
        let file = Attachment { name: name.into(), kind: AttachmentKind::File, ..image() };
        s.act_on_attachment(
            AccountId::new("@ada:example.org"),
            &file,
            AttachmentAction::Open,
            &mut rune::Tx::default(),
        );
        assert!(commands.try_next().is_none(), "{name} should stay available through Download only");
    }
}

#[test]
fn closing_a_preview_should_dismiss_its_context_menu() {
    let (mut s, _) = state();
    crate::demo::seed(&mut s);
    s.open_attachment(
        &matrix_core::TimelineKey::room(crate::demo::DEMO_THREAD.0),
        "$attachment",
        &image(),
        &mut rune::Tx::default(),
    );
    s.popover = Some(super::super::Popover::AttachmentMenu { at: (100, 100) });
    s.close_preview();
    assert!(s.popover.is_none());
}

#[test]
fn a_chosen_download_path_should_save_the_original_to_that_path() {
    let (s, mut commands) = state();
    let mut rt = rune::Runtime::new(s, crate::ui::view, (1200.0, 760.0), rune::Env::new(true, 1.0));
    let account = AccountId::new("@ada:example.org");
    let file = image();
    rt.update(|s, tx| s.act_on_attachment(account.clone(), &file, AttachmentAction::Download, tx));
    rt.frame(0.0);
    let (kind, options) = rt.file_dialog().unwrap();
    assert_eq!((kind, options.file_name.as_deref()), (rune::FileDialogKind::Save, Some("photo.png")));

    let path = std::env::temp_dir().join("photo.png");
    rt.resolve_file_dialog(Some(path.clone())).unwrap();
    rt.frame(0.0);

    assert!(matches!(
        commands.try_next(),
        Some((_, Command::SaveMedia { account: requested, media, path: chosen }))
            if requested == account && Some(&media) == file.media.as_ref() && chosen == path
    ));
}

#[test]
fn an_opened_file_should_go_to_the_system_once_saved() {
    let (mut s, mut commands) = state();
    s.act_on_attachment(AccountId::new("@ada:example.org"), &image(), AttachmentAction::Open, &mut rune::Tx::default());
    let (request, command) = commands.try_next().unwrap();
    let Command::SaveMedia { path, .. } = command else { panic!("download original") };
    s.apply(Event::Finished { request, result: Ok(()) }, &mut rune::Tx::default());
    assert_eq!(s.shell.path_requests(), [rune::PathRequest { path, action: rune::PathAction::Open }]);
}

/// Saves `image()` to `path`, as the save dialog's answer does, and has it finish.
fn download(s: &mut State, commands: &mut DetachedCommands, path: &str) {
    let (media, path) = (MediaRef::opaque("original"), std::path::PathBuf::from(path));
    let account = AccountId::new("@ada:example.org");
    s.dispatch(Command::SaveMedia { account, media: media.clone(), path: path.clone() }, Purpose::Save { media, path });
    let (request, _) = commands.try_next().unwrap();
    s.apply(Event::Finished { request, result: Ok(()) }, &mut rune::Tx::default());
}

#[test]
fn a_file_not_downloaded_should_have_no_folder_to_show() {
    let (s, _) = state();
    assert_eq!(s.downloaded(&image()), None);
}

#[test]
fn a_downloaded_file_should_be_shown_in_the_folder_it_was_saved_in() {
    let (mut s, mut commands) = state();
    download(&mut s, &mut commands, "/home/ada/Downloads/photo.png");
    s.act_on_attachment(
        AccountId::new("@ada:example.org"),
        &image(),
        AttachmentAction::Reveal,
        &mut rune::Tx::default(),
    );
    let path = std::path::PathBuf::from("/home/ada/Downloads/photo.png");
    assert_eq!(s.downloaded(&image()), Some(path.as_path()));
    assert_eq!(s.shell.path_requests(), [rune::PathRequest { path, action: rune::PathAction::Reveal }]);
}

#[test]
fn a_failed_download_should_have_no_folder_to_show() {
    let (mut s, mut commands) = state();
    let media = MediaRef::opaque("original");
    let path = std::path::PathBuf::from("/home/ada/Downloads/photo.png");
    let account = AccountId::new("@ada:example.org");
    s.dispatch(Command::SaveMedia { account, media: media.clone(), path: path.clone() }, Purpose::Save { media, path });
    let (request, _) = commands.try_next().unwrap();
    s.apply(Event::Finished { request, result: Err("disk full".into()) }, &mut rune::Tx::default());
    assert_eq!(s.downloaded(&image()), None);
}

#[test]
fn dragging_an_attachment_out_should_promise_its_file_under_its_own_name() {
    let (s, _) = state();
    let item = s.drag_attachment(&AccountId::new("@ada:example.org"), &image()).expect("a drag");
    let names: Vec<&str> = item.promises().iter().map(rune::PromisedFile::name).collect();
    assert_eq!(names, ["photo.png"]);
}

#[test]
fn an_attachment_without_media_should_not_drag_out() {
    let (s, _) = state();
    let file = Attachment { media: None, ..image() };
    assert!(s.drag_attachment(&AccountId::new("@ada:example.org"), &file).is_none());
}

/// Drops `file`'s promise at `dest` on a thread of its own, as a drop target would, and returns
/// the command the engine was asked, with the thread's outcome.
fn drop_at(
    s: &State,
    commands: &mut DetachedCommands,
    dest: std::path::PathBuf,
) -> (RequestId, Command, std::thread::JoinHandle<std::io::Result<()>>) {
    let item = s.drag_attachment(&AccountId::new("@ada:example.org"), &image()).expect("a drag");
    let promise = item.promises()[0].clone();
    let dropped = std::thread::spawn(move || promise.fulfill_to(&dest));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if let Some((request, command)) = commands.try_next() {
            return (request, command, dropped);
        }
        assert!(std::time::Instant::now() < deadline, "the drop asked the engine nothing");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn a_dropped_attachment_should_be_saved_where_the_other_app_asked() {
    let (s, mut commands) = state();
    let dest = std::env::temp_dir().join("dropped-photo.png");
    let (request, command, dropped) = drop_at(&s, &mut commands, dest.clone());
    s.media_drops.claim(Event::Finished { request, result: Ok(()) });
    let _ = dropped.join();
    let Command::SaveMedia { account, media, path } = command else { panic!("a save, not {command:?}") };
    assert_eq!((account.as_str(), media, path), ("@ada:example.org", MediaRef::opaque("original"), dest));
}

#[test]
fn a_drop_should_land_once_the_engine_has_saved_it() {
    let (s, mut commands) = state();
    let (request, _, dropped) = drop_at(&s, &mut commands, std::env::temp_dir().join("landed-photo.png"));
    assert!(s.media_drops.claim(Event::Finished { request, result: Ok(()) }).is_none(), "the drop's answer");
    assert!(dropped.join().expect("the drop ran").is_ok());
}

#[test]
fn a_drop_the_engine_could_not_save_should_fail_with_why() {
    let (s, mut commands) = state();
    let (request, _, dropped) = drop_at(&s, &mut commands, std::env::temp_dir().join("failed-photo.png"));
    s.media_drops.claim(Event::Finished { request, result: Err("offline".into()) });
    let error = dropped.join().expect("the drop ran").expect_err("no file");
    assert_eq!(error.to_string(), "offline");
}

#[test]
fn answers_to_the_apps_own_commands_should_pass_the_drops_by() {
    let (s, _) = state();
    let answer = Event::Finished { request: RequestId(7), result: Ok(()) };
    assert!(s.media_drops.claim(answer).is_some());
}
