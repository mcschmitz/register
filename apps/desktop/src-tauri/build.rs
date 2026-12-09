/// Every command the window may call. Declaring them makes each one need an `allow-…`
/// permission, which `capabilities/main.json` grants to the main window only.
const COMMANDS: &[&str] = &[
    "app_info",
    "subscribe",
    "list_registers",
    "open_storage_setup",
    "choose_folder",
    "check_setup_code",
    "forget_setup_code",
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
    "list_members",
    "invite_member",
    "copy_invite",
    "save_invite",
    "forget_created_invite",
    "remove_access",
    "trash_retention",
    "set_trash_retention",
    "storage_usage",
    "preview_erase",
    "erase",
];

fn main() {
    let manifest = tauri_build::AppManifest::new().commands(COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("failed to run the Tauri build script");
}
