//! Two members on two computers share one project through a bucket that is a local folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use register_core::engine::*;
use register_core::provision::ProvisionError;
use register_core::store::StoreError;

/// Made by `setup/google/setup_code.py register-band-k3x9` from a key file for
/// `register-admin@register-band-k3x9.iam.gserviceaccount.com`.
const SETUP_CODE: &str = "register-setup1-pdng3d3pjpbtaeehx7flrv3lvon77vsxfilbtqqqcfaqrfbuxfswpwveeruxddd5o7nvax5yte36d3q6t2556ak2m55zf2baa4stztfb5kcmmmeubyk7tabovg4jdck6p2xynkkh26j4beqlme5rgsun7mat2mai7mlbtzhmsrqdaz7dsixrjijedgixh42ekhhqhdwol7zoe4vrxs5l5on5lpyuusg4tzzbcswg65mdzlzxwpl3p5ohyn5tc6zjhzrzomnt4uniol4wyxtospzeljcu2oaeykdfh7pxjixbwmxx45d2pre3krgxtj5yvgye3vafvpizjhnd5dniluh2htfsz36cn2isu22vrw6ckp7slfsbshhb7absjmeg3m";

/// Every register lives in `bucket`; member credentials are well-formed but fake.
struct LocalBucket {
    bucket: PathBuf,
}

impl Provider for LocalBucket {
    fn store(&self, _: &RemoteLocation, _: &Credential) -> Result<RemoteStore, StoreError> {
        RemoteStore::local(&self.bucket)
    }

    fn provisioner(
        &self,
        _: &RemoteLocation,
        _: &Credential,
    ) -> Result<Box<dyn Provisioner>, ProvisionError> {
        Ok(Box::new(FakeMembers))
    }
}

struct FakeMembers;

#[async_trait]
impl Provisioner for FakeMembers {
    async fn bucket_problems(&self) -> Result<Vec<BucketProblem>, ProvisionError> {
        Ok(Vec::new())
    }

    async fn check_member_management(&self) -> Result<MemberRights, ProvisionError> {
        Ok(MemberRights::Confirmed)
    }

    async fn add_member(&self, member: &Author) -> Result<Credential, ProvisionError> {
        let key = serde_json::json!({
            "type": "service_account",
            "private_key_id": "0123456789abcdef",
            "private_key": "-----BEGIN PRIVATE KEY-----\nfake\n-----END PRIVATE KEY-----\n",
            "client_email": format!("m-{}@register-band-k3x9.iam.gserviceaccount.com", member.id),
            "token_uri": "https://oauth2.googleapis.com/token",
        });
        Ok(Credential::GcsServiceAccountKey(Secret::new(
            key.to_string(),
        )))
    }

    async fn members(&self) -> Result<Vec<MemberAccess>, ProvisionError> {
        Ok(Vec::new())
    }

    async fn revoke(&self, _: MemberId) -> Result<(), ProvisionError> {
        Ok(())
    }
}

fn write(root: &Path, path: &str, content: &str) {
    let native = root.join(path);
    std::fs::create_dir_all(native.parent().unwrap()).unwrap();
    std::fs::write(native, content).unwrap();
}

fn read(root: &Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap()
}

fn no_progress(_: Progress) {}

/// Using `compared` as shown, with `choices`.
fn settled(compared: &FolderComparison, choices: &[(&str, ConflictChoice)]) -> Settled {
    let renamed = compared.folder_returned && compared.folder != "Song";
    Settled {
        to: compared.target_version,
        shown: compared.shown.clone(),
        choices: (choices.iter())
            .map(|(path, choice)| (RelPath::new(path).unwrap(), *choice))
            .collect(),
        absent: None,
        folder: renamed.then(|| compared.folder.clone()),
    }
}

async fn status(register: &Register, project: ProjectId) -> ProjectStatus {
    let list = register.projects().await.unwrap();
    list.projects
        .iter()
        .find(|p| p.id == project)
        .unwrap()
        .status
}

/// Who `register` sees working on `project`, once the others' monitors had time to tell.
/// Alex's monitor runs while this waits.
async fn working_on(register: &Register, project: ProjectId) -> Vec<String> {
    let names = || async {
        let list = register.projects().await.unwrap();
        let summary = list.projects.iter().find(|p| p.id == project).unwrap();
        let names = summary.activity.iter().map(|a| a.member.name.clone());
        names.collect::<Vec<_>>()
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let names = names().await;
        if !names.is_empty() || tokio::time::Instant::now() > deadline {
            return names;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn quick() -> Settings {
    let short = Duration::from_millis(20);
    Settings {
        poll_every: short,
        quiet: short,
        max_delay: short,
        settle: Duration::ZERO,
        rescan_watched: short,
        rescan_unwatched: short,
        ..Settings::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_members_add_edit_conflict_restore_trash_and_erase_a_project() {
    let bucket = tempfile::tempdir().unwrap();
    let provider: Arc<dyn Provider> = Arc::new(LocalBucket {
        bucket: bucket.path().to_owned(),
    });
    let computer = || Engine::new(Arc::new(MemoryKeychain::default()), provider.clone());
    let (kims_folder, alexs_folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kims, alexs) = (kims_folder.path(), alexs_folder.path());

    let setup = OwnerSetup::parse(SETUP_CODE).unwrap();
    let kim = computer()
        .create_register(&setup, "Band", "Kim", kims)
        .await
        .unwrap();
    let code = kim.invite("Alex", None).await.unwrap();
    let alex = computer()
        .join_register(code.expose(), None, alexs)
        .await
        .unwrap();
    assert_eq!(alex.info().name, "Band");

    // Live's analysis files stay out, and a set it cannot read is a warning, not a blocker.
    write(kims, "Song/Song.als", "kim 1");
    write(kims, "Song/Samples/kick.wav", "kick");
    write(kims, "Song/Samples/kick.wav.asd", "analysis");
    assert_eq!(kim.new_folders().await.unwrap()[0].file_count, 2);
    let preview = kim.preview_add("Song").await.unwrap();
    let paths: Vec<&str> = preview.changes.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["Samples/kick.wav", "Song.als"]);
    assert!(matches!(
        &preview.warnings[..],
        [Warning::SetUnreadable { .. }]
    ));
    let song = kim.add("Song", "first", &no_progress).await.unwrap().id;

    let reported = Mutex::new(Vec::new());
    let downloaded = alex
        .download(song, &|progress| reported.lock().unwrap().push(progress))
        .await
        .unwrap();
    assert_eq!(downloaded.version, 1);
    assert_eq!(read(alexs, "Song/Song.als"), "kim 1");
    let reported = reported.into_inner().unwrap();
    let mut phases: Vec<Phase> = reported.iter().map(|p| p.phase).collect();
    phases.dedup();
    assert_eq!(
        phases,
        [Phase::Preparing, Phase::Downloading, Phase::Finishing]
    );
    let last = reported.last().unwrap();
    assert_eq!((last.done_files, last.done_bytes), (2, 9));

    let (monitor, control) = alex.monitor(quick()).unwrap();
    let monitoring = tokio::spawn(monitor.run(|_| {}));
    write(kims, "Song/Song.als", "kim 2");
    write(alexs, "Song/Song.als", "alex 2");
    assert_eq!(working_on(&kim, song).await, ["Alex"]);
    drop(control);
    monitoring.await.unwrap();
    kim.share(song, "louder", &no_progress).await.unwrap();
    let shared = alex.shared_version(song, 2).await.unwrap().unwrap();
    assert_eq!(
        (shared.name.as_str(), shared.author.name.as_str()),
        ("Song", "Kim")
    );
    assert_eq!(shared.message, "louder");
    assert_eq!(
        alex.local_name(song).await.unwrap().as_deref(),
        Some("Song")
    );
    let late = alex.share(song, "mine", &no_progress).await;
    assert!(matches!(late, Err(Error::NewerVersionExists)));

    let preview = alex.preview_update(song, &BTreeMap::new()).await.unwrap();
    let conflict = &preview.conflicts[0];
    assert_eq!(conflict.theirs.name, "Kim");
    assert_eq!(preview.backed_up, []);
    let copy = conflict.copy.clone().unwrap();
    // A version shared after the preview is not applied unseen.
    write(kims, "Song/Samples/snare.wav", "snare");
    kim.share(song, "snare", &no_progress).await.unwrap();
    let to = preview.target_version;
    let no_choices = BTreeMap::new();
    let updated = alex.update(song, to, &no_choices, &no_progress).await;
    assert_eq!(updated.unwrap().version, 2);
    assert_eq!(read(alexs, "Song/Song.als"), "kim 2");
    assert_eq!(read(&alexs.join("Song"), copy.as_str()), "alex 2");
    assert!(!alexs.join("Song/Samples/snare.wav").exists());
    let state = status(&alex, song).await;
    assert_eq!(state, ProjectStatus::LocalChangesAndUpdate);

    let preview = alex.preview_restore(song, 1).await.unwrap();
    assert_eq!(preview.backed_up, [copy]);
    let restored = alex.restore(song, 1, "", &no_progress).await.unwrap();
    assert_eq!(
        (restored.version.number, restored.version.restored_from),
        (4, Some(1))
    );
    assert_eq!(read(alexs, "Song/Song.als"), "kim 1");
    assert_eq!(alex.backups().await.unwrap().len(), 1);

    kim.trash(song, "").await.unwrap();
    assert_eq!(status(&alex, song).await, ProjectStatus::InTrash);
    let back = alex.put_back(song, "").await.unwrap();
    assert_eq!((back.number, back.restored_from), (6, Some(4)));
    let to = (kim.preview_update(song, &BTreeMap::new()).await.unwrap()).target_version;
    kim.update(song, to, &BTreeMap::new(), &no_progress)
        .await
        .unwrap();
    assert_eq!(read(kims, "Song/Song.als"), "kim 1");
    assert!(!kims.join("Song/Samples/snare.wav").exists());
    assert_eq!(status(&kim, song).await, ProjectStatus::UpToDate);

    let kept = alex.set_trash_retention(TrashRetention::Never).await;
    assert!(matches!(kept, Err(Error::NotOwner)));
    kim.set_trash_retention(TrashRetention::Days(3))
        .await
        .unwrap();
    kim.trash(song, "").await.unwrap();
    let erased_on = alex.project(song).await.unwrap().summary.erased_on.unwrap();
    let in_three_days = Timestamp::now()
        .checked_add(Duration::from_secs(3 * 24 * 60 * 60))
        .unwrap();
    let off_by = (erased_on.since(in_three_days)).or_else(|| in_three_days.since(erased_on));
    assert!(off_by.unwrap() < Duration::from_secs(60));
    let preview = kim.preview_erase(song).await.unwrap();
    assert!(preview.versions == 7 && preview.frees_bytes > 0);
    assert!(matches!(alex.erase(song).await, Err(Error::NotOwner)));
    kim.erase(song).await.unwrap();
    assert!(kim.projects().await.unwrap().projects.is_empty());

    // Alex's app forgets the project; the folder stays and can be shared as a new project.
    let (monitor, control) = alex.monitor(quick()).unwrap();
    let monitoring = tokio::spawn(monitor.run(|_| {}));
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while alex.add("Song", "again", &no_progress).await.is_err() {
        assert!(
            std::time::Instant::now() < deadline,
            "the project was not forgotten"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(control);
    monitoring.await.unwrap();
    assert_eq!(read(alexs, "Song/Song.als"), "kim 1");
    let usage = kim.storage_usage().await.unwrap();
    assert_eq!(usage.projects.len(), 1);
}

/// Makes `link` a symbolic link to the folder `original`; on Windows a junction.
fn link_folder(original: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(original, link).unwrap();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(original)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

#[tokio::test]
async fn a_project_folder_that_is_a_link_is_listed_as_unavailable_next_to_the_others() {
    let bucket = tempfile::tempdir().unwrap();
    let provider: Arc<dyn Provider> = Arc::new(LocalBucket {
        bucket: bucket.path().to_owned(),
    });
    let folder = tempfile::tempdir().unwrap();
    let setup = OwnerSetup::parse(SETUP_CODE).unwrap();
    let kim = Engine::new(Arc::new(MemoryKeychain::default()), provider)
        .create_register(&setup, "Band", "Kim", folder.path())
        .await
        .unwrap();
    write(folder.path(), "Song/Song.als", "song");
    write(folder.path(), "Beat/Beat.als", "beat");
    kim.add("Song", "first", &no_progress).await.unwrap();
    kim.add("Beat", "first", &no_progress).await.unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::rename(folder.path().join("Beat"), elsewhere.path().join("Beat")).unwrap();
    link_folder(&elsewhere.path().join("Beat"), &folder.path().join("Beat"));

    let list = kim.projects().await.unwrap();

    let listed: Vec<_> = (list.projects.iter())
        .map(|p| (p.name.as_str(), p.status, p.link.as_deref()))
        .collect();
    assert_eq!(
        listed,
        [
            ("Beat", ProjectStatus::FolderUnavailable, Some("Beat")),
            ("Song", ProjectStatus::UpToDate, None),
        ]
    );
}

/// Kim's register with the projects "Song" and "Beat", and Beat's folder renamed "Beat 2".
async fn beat_renamed(bucket: &Path, folder: &Path) -> (Register, ProjectId) {
    let provider: Arc<dyn Provider> = Arc::new(LocalBucket {
        bucket: bucket.to_owned(),
    });
    let setup = OwnerSetup::parse(SETUP_CODE).unwrap();
    let kim = Engine::new(Arc::new(MemoryKeychain::default()), provider)
        .create_register(&setup, "Band", "Kim", folder)
        .await
        .unwrap();
    write(folder, "Song/Song.als", "song");
    write(folder, "Beat/Beat.als", "beat");
    kim.add("Song", "first", &no_progress).await.unwrap();
    let beat = kim.add("Beat", "first", &no_progress).await.unwrap().id;
    std::fs::rename(folder.join("Beat"), folder.join("Beat 2")).unwrap();
    (kim, beat)
}

#[tokio::test]
async fn a_project_whose_folder_is_missing_is_listed_next_to_the_others() {
    let (bucket, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kim, _) = beat_renamed(bucket.path(), folder.path()).await;

    let list = kim.projects().await.unwrap();

    let listed: Vec<_> = (list.projects.iter())
        .map(|p| (p.name.as_str(), p.status, p.local_changes))
        .collect();
    assert_eq!(
        listed,
        [
            ("Beat", ProjectStatus::FolderMissing, None),
            ("Song", ProjectStatus::UpToDate, None),
        ]
    );
}

#[tokio::test]
async fn a_project_whose_folder_is_missing_is_not_shared_as_having_no_files() {
    let (bucket, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kim, beat) = beat_renamed(bucket.path(), folder.path()).await;

    let shared = kim.share(beat, "emptied", &no_progress).await;

    assert!(
        matches!(&shared, Err(Error::FolderNotFound(name)) if name == "Beat"),
        "{shared:?}"
    );
    assert_eq!(kim.project(beat).await.unwrap().versions.len(), 1);
}

#[tokio::test]
async fn downloading_a_project_whose_folder_is_missing_makes_a_new_folder_next_to_the_old_one() {
    let (bucket, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kim, beat) = beat_renamed(bucket.path(), folder.path()).await;
    write(folder.path(), "Beat 2/Beat.als", "beat, changed");

    let applied = kim.download(beat, &no_progress).await.unwrap();

    assert_eq!(applied.version, 1);
    assert_eq!(read(folder.path(), "Beat/Beat.als"), "beat");
    assert_eq!(read(folder.path(), "Beat 2/Beat.als"), "beat, changed");
    assert_eq!(status(&kim, beat).await, ProjectStatus::UpToDate);
}

#[tokio::test]
async fn downloading_a_version_without_files_again_makes_its_folder() {
    let (bucket, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kim, beat) = beat_renamed(bucket.path(), folder.path()).await;
    std::fs::rename(folder.path().join("Beat 2"), folder.path().join("Beat")).unwrap();
    std::fs::remove_file(folder.path().join("Beat/Beat.als")).unwrap();
    kim.share(beat, "emptied", &no_progress).await.unwrap();
    std::fs::rename(folder.path().join("Beat"), folder.path().join("Beat 2")).unwrap();

    let applied = kim.download(beat, &no_progress).await.unwrap();

    assert_eq!(applied.version, 2);
    assert!(folder.path().join("Beat").is_dir());
    assert_eq!(status(&kim, beat).await, ProjectStatus::UpToDate);
}

#[tokio::test]
async fn a_new_folder_holding_the_files_of_a_project_whose_folder_is_missing_names_it() {
    let (bucket, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kim, _) = beat_renamed(bucket.path(), folder.path()).await;
    write(folder.path(), "Other/Beat.txt", "notes");

    let folders = kim.new_folders().await.unwrap();

    let offered: Vec<_> = (folders.iter())
        .map(|f| (f.name.as_str(), f.missing_project.as_deref()))
        .collect();
    assert_eq!(offered, [("Beat 2", Some("Beat")), ("Other", None)]);
}

#[tokio::test]
async fn files_reached_through_a_link_do_not_make_a_folder_look_like_a_missing_project() {
    let (bucket, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kim, _) = beat_renamed(bucket.path(), folder.path()).await;
    std::fs::remove_dir_all(folder.path().join("Beat 2")).unwrap();
    write(folder.path(), "Song/Samples/Kick.wav", "kick");
    kim.share(song_id(&kim).await, "kick", &no_progress)
        .await
        .unwrap();
    std::fs::rename(folder.path().join("Song"), folder.path().join("Song 2")).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::rename(
        folder.path().join("Song 2/Samples"),
        elsewhere.path().join("Samples"),
    )
    .unwrap();
    link_folder(
        &elsewhere.path().join("Samples"),
        &folder.path().join("Song 2/Samples"),
    );

    let folders = kim.new_folders().await.unwrap();

    let offered: Vec<_> = (folders.iter())
        .map(|f| (f.name.as_str(), f.missing_project.as_deref()))
        .collect();
    assert_eq!(offered, [("Song 2", None)]);
}

async fn song_id(register: &Register) -> ProjectId {
    let list = register.projects().await.unwrap();
    (list.projects.iter())
        .find(|p| p.name == "Song")
        .unwrap()
        .id
}

#[tokio::test]
async fn a_folder_being_added_is_listed_apart_until_its_first_version_exists() {
    let bucket = tempfile::tempdir().unwrap();
    let provider: Arc<dyn Provider> = Arc::new(LocalBucket {
        bucket: bucket.path().to_owned(),
    });
    let folder = tempfile::tempdir().unwrap();
    let setup = OwnerSetup::parse(SETUP_CODE).unwrap();
    let kim = Engine::new(Arc::new(MemoryKeychain::default()), provider)
        .create_register(&setup, "Band", "Kim", folder.path())
        .await
        .unwrap();
    write(folder.path(), "Song/Song.als", "song");

    let adding = kim.start_add("Song", "first").await.unwrap();

    let list = kim.projects().await.unwrap();
    assert_eq!(list.projects, []);
    let listed: Vec<_> = (list.adding.iter())
        .map(|a| (a.id, a.name.as_str(), a.message.as_str()))
        .collect();
    assert_eq!(listed, [(adding.id, "Song", "first")]);
    assert_eq!(kim.new_folders().await.unwrap(), []);
    assert!(matches!(
        kim.project(adding.id).await,
        Err(Error::ProjectNotFound)
    ));
    let reported = Mutex::new(Vec::new());
    let shared = kim
        .continue_add(adding.id, &|p| reported.lock().unwrap().push(p.phase))
        .await
        .unwrap();
    let mut phases = reported.into_inner().unwrap();
    phases.dedup();
    assert_eq!(
        phases,
        [
            Phase::Waiting,
            Phase::Preparing,
            Phase::Uploading,
            Phase::Finishing
        ]
    );
    let list = kim.projects().await.unwrap();
    assert_eq!((list.projects[0].id, list.adding.len()), (shared.id, 0));
}

#[tokio::test]
async fn a_member_who_joins_with_their_own_copy_compares_it_and_shares_on_top() {
    let bucket = tempfile::tempdir().unwrap();
    let provider: Arc<dyn Provider> = Arc::new(LocalBucket {
        bucket: bucket.path().to_owned(),
    });
    let computer = || Engine::new(Arc::new(MemoryKeychain::default()), provider.clone());
    let (kims_folder, alexs_folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kims, alexs) = (kims_folder.path(), alexs_folder.path());
    let setup = OwnerSetup::parse(SETUP_CODE).unwrap();
    let kim = computer()
        .create_register(&setup, "Band", "Kim", kims)
        .await
        .unwrap();
    write(kims, "Song/Song.als", "kim 1");
    write(kims, "Song/Samples/kick.wav", "kick");
    write(kims, "Song/Samples/snare.wav", "snare");
    let song = kim.add("Song", "first", &no_progress).await.unwrap().id;
    let code = kim.invite("Alex", None).await.unwrap();
    let alex = computer()
        .join_register(code.expose(), None, alexs)
        .await
        .unwrap();
    write(alexs, "Song/Song.als", "alex 1");
    write(alexs, "Song/Samples/kick.wav", "kick");
    write(alexs, "Song/idea.wav", "idea");

    let listed = alex.projects().await.unwrap().projects.remove(0);
    assert_eq!(listed.status, ProjectStatus::NotDownloaded);
    assert!(listed.existing_folder);
    let phases = Mutex::new(Vec::new());
    let compared = alex
        .compare_folder(song, None, &|p| phases.lock().unwrap().push(p.phase))
        .await
        .unwrap();
    let paths = |files: &[ComparedFile]| -> Vec<String> {
        files.iter().map(|f| f.path.to_string()).collect()
    };
    assert_eq!(paths(&compared.same), ["Samples/kick.wav"]);
    assert_eq!(paths(&compared.only_shared), ["Samples/snare.wav"]);
    assert_eq!(paths(&compared.only_here), ["idea.wav"]);
    assert_eq!(compared.conflicts.len(), 1);
    assert_eq!(compared.conflicts[0].theirs.name, "Kim");
    assert_eq!(compared.target_version, 1);
    assert_eq!(compared.profile, "ableton-live");
    assert_eq!(read(alexs, "Song/Song.als"), "alex 1");
    let mut phases = phases.into_inner().unwrap();
    phases.dedup();
    assert_eq!(phases, [Phase::Preparing, Phase::Reading]);

    alex.use_folder(song, settled(&compared, &[]), &no_progress)
        .await
        .unwrap();
    let detail = alex.project(song).await.unwrap();
    assert_eq!(detail.summary.status, ProjectStatus::LocalChanges);
    assert!(!detail.summary.existing_folder);
    let local = detail.summary.local_changes.unwrap();
    assert_eq!((local.added, local.changed, local.removed), (2, 0, 0));
    alex.share(song, "my copy", &no_progress).await.unwrap();

    kim.update(song, 2, &BTreeMap::new(), &no_progress)
        .await
        .unwrap();
    assert_eq!(read(kims, "Song/Song.als"), "kim 1");
    assert_eq!(read(kims, "Song/Samples/snare.wav"), "snare");
    assert_eq!(read(kims, "Song/idea.wav"), "idea");
    assert_eq!(status(&kim, song).await, ProjectStatus::UpToDate);
}

/// Kim shares `files` as the Song project and Alex joins; the folders must outlive the test.
async fn joined_after_sharing(
    files: &[(&str, &str)],
) -> (Vec<tempfile::TempDir>, Register, Register, ProjectId) {
    let bucket = tempfile::tempdir().unwrap();
    let provider: Arc<dyn Provider> = Arc::new(LocalBucket {
        bucket: bucket.path().to_owned(),
    });
    let computer = || Engine::new(Arc::new(MemoryKeychain::default()), provider.clone());
    let (kims, alexs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let setup = OwnerSetup::parse(SETUP_CODE).unwrap();
    let kim = computer()
        .create_register(&setup, "Band", "Kim", kims.path())
        .await
        .unwrap();
    for (path, content) in files {
        write(kims.path(), &format!("Song/{path}"), content);
    }
    let song = kim.add("Song", "first", &no_progress).await.unwrap().id;
    let code = kim.invite("Alex", None).await.unwrap();
    let alex = computer()
        .join_register(code.expose(), None, alexs.path())
        .await
        .unwrap();
    (vec![bucket, kims, alexs], kim, alex, song)
}

#[tokio::test]
async fn a_linked_folder_is_refused_before_anything_behind_it_is_counted() {
    let (_dirs, _, alex, song) = joined_after_sharing(&[("Song.als", "kim 1")]).await;
    let elsewhere = tempfile::tempdir().unwrap();
    write(elsewhere.path(), "take.wav", "ten bytes!");
    link_folder(elsewhere.path(), &alex.root().join("Song"));

    let totals = Mutex::new(Vec::new());
    let note = |p: Progress| totals.lock().unwrap().push((p.total_files, p.total_bytes));
    let compared = alex.compare_folder(song, None, &note).await;
    let settled = Settled {
        to: 1,
        shown: String::new(),
        choices: BTreeMap::new(),
        absent: None,
        folder: None,
    };
    let used = alex.use_folder(song, settled, &note).await;

    assert!(matches!(compared, Err(Error::Link(_))), "{compared:?}");
    assert!(matches!(used, Err(Error::Link(_))), "{used:?}");
    assert!(totals.into_inner().unwrap().iter().all(|&t| t == (0, 0)));
}

#[tokio::test]
async fn shared_files_a_folders_kind_would_ignore_are_added_and_stay_shared() {
    let shared = [("take.wav", "take"), ("take.wav.asd", "analysis")];
    let (_dirs, _, alex, song) = joined_after_sharing(&shared).await;
    write(alex.root(), "Song/Song.als", "alex 1");

    let compared = alex.compare_folder(song, None, &no_progress).await.unwrap();
    alex.use_folder(song, settled(&compared, &[]), &no_progress)
        .await
        .unwrap();

    let only_shared: Vec<&str> = compared
        .only_shared
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(only_shared, ["take.wav", "take.wav.asd"]);
    let detail = alex.project(song).await.unwrap();
    let changes: Vec<_> = (detail.local_file_changes.iter())
        .map(|c| (c.path.as_str(), c.kind))
        .collect();
    assert_eq!(changes, [("Song.als", FileChangeKind::Added)]);
    let shared = alex.share(song, "my set", &no_progress).await.unwrap();
    assert_eq!(shared.changes.removed, 0);
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_holding_only_what_blocks_a_scan_is_offered_for_comparison() {
    let (_dirs, _, alex, song) = joined_after_sharing(&[("Song.als", "kim 1")]).await;
    std::fs::create_dir_all(alex.root().join("Song/Empty")).unwrap();
    let existing = || async { alex.projects().await.unwrap().projects[0].existing_folder };
    assert!(!existing().await);

    std::os::unix::fs::symlink("/nowhere", alex.root().join("Song/broken")).unwrap();

    assert!(existing().await);
    assert!(matches!(
        alex.compare_folder(song, None, &no_progress).await,
        Err(Error::BlockedByFiles(_))
    ));
}

#[tokio::test]
async fn a_folder_back_with_other_files_is_compared_with_the_version_on_this_computer() {
    let (_dirs, kim, alex, song) = joined_after_sharing(&[("Song.als", "kim 1")]).await;
    alex.download(song, &no_progress).await.unwrap();
    write(kim.root(), "Song/Song.als", "kim 2");
    kim.share(song, "second", &no_progress).await.unwrap();
    std::fs::remove_dir_all(alex.root().join("Song")).unwrap();

    let missing = alex.projects().await.unwrap().projects.remove(0);
    write(alex.root(), "Song/Song.als", "another copy");
    let back = alex.projects().await.unwrap().projects.remove(0);
    let compared = alex.compare_folder(song, None, &no_progress).await.unwrap();
    let choices = [("Song.als", ConflictChoice::KeepMine)];
    alex.use_folder(song, settled(&compared, &choices), &no_progress)
        .await
        .unwrap();

    assert_eq!(missing.status, ProjectStatus::FolderMissing);
    assert!(!missing.existing_folder);
    assert_eq!(back.status, ProjectStatus::FolderReturned);
    assert_eq!(back.local_changes, None);
    assert!(!back.existing_folder);
    assert!(compared.folder_returned);
    assert_eq!(compared.target_version, 1);
    assert_eq!(
        status(&alex, song).await,
        ProjectStatus::LocalChangesAndUpdate
    );
}

#[tokio::test]
async fn a_kept_copy_of_a_kind_the_folder_ignores_stays_one_of_the_changes_and_is_shared() {
    let shared = [("take.wav", "take"), ("take.wav.asd", "kim's analysis")];
    let (_dirs, _, alex, song) = joined_after_sharing(&shared).await;
    write(alex.root(), "Song/Song.als", "alex 1");
    write(alex.root(), "Song/take.wav.asd", "alex's analysis");

    let compared = alex.compare_folder(song, None, &no_progress).await.unwrap();
    alex.use_folder(song, settled(&compared, &[]), &no_progress)
        .await
        .unwrap();
    let detail = alex.project(song).await.unwrap();
    let shared = alex.share(song, "mine", &no_progress).await.unwrap();

    let copy = compared.conflicts[0].copy.clone().unwrap();
    assert!(copy.as_str().ends_with(".asd"), "{copy}");
    let changes: Vec<&str> = (detail.local_file_changes.iter())
        .map(|c| c.path.as_str())
        .collect();
    assert_eq!(changes, ["Song.als", copy.as_str()]);
    assert_eq!((shared.changes.added, shared.changes.removed), (2, 0));
}

#[tokio::test]
async fn a_folder_differing_only_in_a_shared_file_its_kind_ignores_is_compared_not_replaced() {
    let (_dirs, _, alex, song) = joined_after_sharing(&[("take.wav.asd", "kim's analysis")]).await;
    std::fs::create_dir_all(alex.root().join("Song/Ableton Project Info")).unwrap();
    write(alex.root(), "Song/take.wav.asd", "alex's analysis");

    let listed = alex.projects().await.unwrap().projects.remove(0);
    let downloaded = alex.download(song, &no_progress).await;
    let totals = Mutex::new(Vec::new());
    let note = |p: Progress| totals.lock().unwrap().push((p.phase, p.total_files));
    let compared = alex.compare_folder(song, None, &note).await.unwrap();

    assert!(listed.existing_folder);
    assert!(
        matches!(downloaded, Err(Error::FolderNotEmpty(_))),
        "{downloaded:?}"
    );
    assert_eq!(read(alex.root(), "Song/take.wav.asd"), "alex's analysis");
    assert!(totals.into_inner().unwrap().contains(&(Phase::Reading, 1)));
    assert_eq!(compared.conflicts.len(), 1);
}

#[tokio::test]
async fn a_folder_holding_only_what_the_project_ignores_downloads_as_offered() {
    let (_dirs, _, alex, song) = joined_after_sharing(&[("Song.als", "kim 1")]).await;
    write(alex.root(), "Song/take.wav.asd", "alex's analysis");

    let listed = alex.projects().await.unwrap().projects.remove(0);
    alex.download(song, &no_progress).await.unwrap();

    assert!(!listed.existing_folder);
    assert_eq!(read(alex.root(), "Song/Song.als"), "kim 1");
    assert_eq!(read(alex.root(), "Song/take.wav.asd"), "alex's analysis");
    assert_eq!(status(&alex, song).await, ProjectStatus::UpToDate);
}

#[tokio::test]
async fn a_missing_project_takes_its_folder_under_a_new_name_and_keeps_its_name() {
    let (bucket, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kim, beat) = beat_renamed(bucket.path(), folder.path()).await;

    let offered = kim.folders_for(beat).await.unwrap();
    let compared = kim
        .compare_folder(beat, Some("Beat 2"), &no_progress)
        .await
        .unwrap();
    write(folder.path(), "Beat 2/Beat.als", "beat 2");
    let shared = kim.share(beat, "second", &no_progress).await.unwrap();

    assert_eq!(offered[0].name, "Beat 2");
    assert_eq!(offered[0].missing_project_id, Some(beat));
    assert!(compared.reconnected);
    assert_eq!(compared.folder, "Beat 2");
    assert_eq!(shared.number, 2);
    let summary = kim.project(beat).await.unwrap().summary;
    assert_eq!(summary.name, "Beat");
    assert_eq!(summary.status, ProjectStatus::UpToDate);
    assert_eq!(summary.folder, Some(kim.root().join("Beat 2")));
    let new_folders = kim.new_folders().await.unwrap();
    assert!(
        new_folders.iter().all(|f| f.name != "Beat 2"),
        "{new_folders:?}"
    );
}

#[tokio::test]
async fn a_folder_under_a_new_name_that_differs_is_compared_and_used_as_chosen() {
    let (bucket, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kim, beat) = beat_renamed(bucket.path(), folder.path()).await;
    write(folder.path(), "Beat 2/Beat.als", "beat by someone");

    let compared = kim
        .compare_folder(beat, Some("Beat 2"), &no_progress)
        .await
        .unwrap();
    let before = status(&kim, beat).await;
    let choices = [("Beat.als", ConflictChoice::KeepMine)];
    kim.use_folder(beat, settled(&compared, &choices), &no_progress)
        .await
        .unwrap();

    assert!(!compared.reconnected);
    assert!(compared.folder_returned);
    assert_eq!(compared.conflicts.len(), 1);
    assert_eq!(before, ProjectStatus::FolderMissing);
    assert_eq!(status(&kim, beat).await, ProjectStatus::LocalChanges);
    assert_eq!(read(folder.path(), "Beat 2/Beat.als"), "beat by someone");
    assert!(!folder.path().join("Beat").exists());
}

#[tokio::test]
async fn a_folder_name_that_is_not_directly_in_the_register_is_refused_before_anything_is_counted()
{
    let (bucket, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kim, beat) = beat_renamed(bucket.path(), folder.path()).await;
    write(folder.path(), "Beat 2/inside/Beat.als", "beat");

    let totals = Mutex::new(Vec::new());
    let note = |p: Progress| totals.lock().unwrap().push(p.total_files);
    let compared = kim.compare_folder(beat, Some("Beat 2/inside"), &note).await;

    assert!(
        matches!(&compared, Err(Error::InvalidFolderName { name, .. }) if name == "Beat 2/inside"),
        "{compared:?}"
    );
    assert!(totals.into_inner().unwrap().iter().all(|&t| t == 0));
}

#[tokio::test]
async fn a_folder_that_changed_after_its_comparison_was_shown_is_compared_again() {
    let (bucket, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kim, beat) = beat_renamed(bucket.path(), folder.path()).await;
    write(folder.path(), "Beat 2/extra.txt", "extra");
    let compared = kim.compare_folder(beat, Some("Beat 2"), &no_progress).await;
    let compared = compared.unwrap();
    assert!(compared.conflicts.is_empty() && compared.only_shared.is_empty());
    // Another comparison takes the register's kept hashes in between.
    write(folder.path(), "Drums/Beat.als", "another beat");
    kim.compare_folder(beat, Some("Drums"), &no_progress)
        .await
        .unwrap();

    std::fs::rename(folder.path().join("Beat 2"), folder.path().join("Beat 3")).unwrap();
    write(folder.path(), "Beat 2/Beat.als", "someone else's beat");
    let used = kim
        .use_folder(beat, settled(&compared, &[]), &no_progress)
        .await;

    assert!(
        matches!(&used, Err(Error::ChangedSinceCompared(f)) if f == "Beat 2"),
        "{used:?}"
    );
    let names: Vec<_> = std::fs::read_dir(folder.path().join("Beat 2"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["Beat.als"]);
    assert_eq!(
        read(folder.path(), "Beat 2/Beat.als"),
        "someone else's beat"
    );
    assert_eq!(status(&kim, beat).await, ProjectStatus::FolderMissing);
}

#[tokio::test]
async fn a_project_named_like_a_folder_another_project_uses_is_not_offered_that_folder() {
    let (bucket, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kim, beat) = beat_renamed(bucket.path(), folder.path()).await;
    kim.compare_folder(beat, Some("Beat 2"), &no_progress)
        .await
        .unwrap();
    let provider: Arc<dyn Provider> = Arc::new(LocalBucket {
        bucket: bucket.path().to_owned(),
    });
    let alexs = tempfile::tempdir().unwrap();
    let code = kim.invite("Alex", None).await.unwrap();
    let alex = Engine::new(Arc::new(MemoryKeychain::default()), provider)
        .join_register(code.expose(), None, alexs.path())
        .await
        .unwrap();
    write(alexs.path(), "Beat 2/Beat 2.als", "alex's beat");
    let other = alex.add("Beat 2", "first", &no_progress).await.unwrap().id;

    let list = kim.projects().await.unwrap();
    let listed = list.projects.iter().find(|p| p.id == other).unwrap();
    let downloaded = kim.download(other, &no_progress).await;

    assert_eq!(listed.status, ProjectStatus::NotDownloaded);
    assert!(!listed.existing_folder);
    assert!(
        matches!(&downloaded, Err(Error::AlreadyAProject(f)) if f == "Beat 2"),
        "{downloaded:?}"
    );
}

#[tokio::test]
async fn a_folder_holding_a_projects_files_comes_first_for_it_even_if_another_has_them_too() {
    let (bucket, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (kim, beat) = beat_renamed(bucket.path(), folder.path()).await;
    write(folder.path(), "Drums/Beat.als", "beat");
    let drums = kim.add("Drums", "first", &no_progress).await.unwrap().id;
    std::fs::remove_dir_all(folder.path().join("Drums")).unwrap();
    write(folder.path(), "A sketch/idea.als", "idea");

    let for_beat = kim.folders_for(beat).await.unwrap();
    let for_drums = kim.folders_for(drums).await.unwrap();

    for (offered, project) in [(&for_beat, beat), (&for_drums, drums)] {
        assert_eq!(offered[0].name, "Beat 2");
        assert_eq!(offered[0].missing_project_id, Some(project));
    }
}
