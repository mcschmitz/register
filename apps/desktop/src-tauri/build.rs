/// Every command the window may call. Declaring them makes each one need an `allow-…`
/// permission, which `capabilities/main.json` grants to the main window only.
const COMMANDS: &[&str] = &[
    "app_info",
    "subscribe",
    "list_registers",
    "open_storage_setup",
    "choose_folder",
    "create_register",
    "check_invite",
    "forget_invite",
    "join_register",
    "locate_register",
    "forget_register",
    "show_in_file_manager",
    "list_projects",
    "get_project",
    "list_new_folders",
    "preview_add",
    "add_project",
    "download",
    "preview_share",
    "share",
    "preview_update",
    "update",
    "preview_restore",
    "restore",
    "free_up_space",
    "move_to_trash",
    "put_back",
    "left_over",
    "remove_backup",
    "remove_staged",
];

fn main() {
    let manifest = tauri_build::AppManifest::new().commands(COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("failed to run the Tauri build script");
}
