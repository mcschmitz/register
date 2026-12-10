import unittest

from ci_scope import select


class FeatureChecks(unittest.TestCase):
    def test_change_scope(self):
        cases = [
            ("docs/architecture.md", set(), False),
            ("setup/google/README.md", set(), False),
            ("apps/desktop/src/app/App.tsx", {"desktop"}, False),
            ("apps/desktop/src-tauri/src/lib.rs", {"register-desktop"}, False),
            ("crates/register-cli/src/main.rs", {"register-cli"}, False),
            ("crates/register-core/tests/two_members.rs", {"register-core"}, False),
            ("crates/register-core/tests/contract/mod.rs", {"register-core"}, True),
            ("crates/register-core/src/store/blob.rs", {"register-core", "register-cli", "register-desktop"}, True),
            ("crates/register-core/src/scan/mod.rs", {"register-core", "register-cli", "register-desktop"}, False),
            ("Cargo.lock", {"register-core", "register-cli", "register-desktop"}, True),
            ("new-project/build.sh", {""}, True),
        ]
        for path, projects, emulators in cases:
            with self.subTest(path=path):
                scope = select([path], full=False)
                selected = {target.split(":")[0] for target in scope["targets"].split()}
                self.assertEqual(selected, projects)
                self.assertEqual(scope["emulators"], emulators)
                self.assertEqual(scope["platforms"], "linux" if projects else "none")

    def test_ci_and_workspace_changes_validate_configuration(self):
        scope = select([".github/workflows/checks.yml", ".moon/workspace.yml"], full=False)
        self.assertTrue(scope["workflows"] and scope["moon"])
        self.assertEqual(scope["platforms"], "none")
        self.assertFalse(scope["emulators"])

    def test_mixed_change_keeps_each_required_check(self):
        scope = select(["apps/desktop/src/main.tsx", "crates/register-core/tests/emulators.rs"], full=False)
        self.assertIn("desktop:test", scope["targets"].split())
        self.assertIn("register-core:test", scope["targets"].split())
        self.assertTrue(scope["emulators"])
        self.assertTrue(scope["rust"])
        self.assertFalse(scope["webview"])

    def test_full_run_overrides_path_selection(self):
        scope = select(["README.md"], full=True)
        self.assertEqual(scope["platforms"], "all")
        self.assertEqual(set(scope["targets"].split()), {":format", ":lint", ":test"})
        self.assertTrue(scope["emulators"])
