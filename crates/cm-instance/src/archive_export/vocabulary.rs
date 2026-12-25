//! The names the isolated copier may refuse with, the same lists as `CODES`, `TOOLS` and the
//! words of `CAUSES` in `cm-archive-copy.py`. The worker is not trusted, so the log only ever gets
//! one of these.

/// What an answer outside these lists is logged as.
pub(super) const OTHER: &str = "other";

const CODES: &[&str] = &[
    "archive_copy_failed",
    "cleanup_failed",
    "codex_sign_in_in_keyring",
    "config_directory_limit",
    "copied_device_changed",
    "copied_file_attributes_changed",
    "copied_file_content_changed",
    "copied_file_metadata_changed",
    "copied_file_type_changed",
    "copied_hardlinks_changed",
    "copied_link_changed",
    "cyclic_guest_link",
    "duplicate_partition",
    "duplicate_partition_identifier",
    "escaping_guest_link",
    "external_or_missing_session_alias",
    "file_name_limit",
    "filesystem_attributes_unavailable",
    "filesystem_copy_failed",
    "filesystem_entry_limit",
    "filesystem_identity_changed",
    "filesystem_read_failed",
    "filesystem_tool_failed",
    "filesystem_tool_timeout",
    "filesystem_tools_unavailable",
    "incorrect_loop_access",
    "invalid_ext4_geometry",
    "invalid_fat_identifier",
    "invalid_file_list",
    "invalid_filesystem_attributes",
    "invalid_gpt",
    "invalid_gpt_bounds",
    "invalid_guest_link",
    "invalid_home",
    "invalid_identifier",
    "invalid_loop_device",
    "invalid_partition",
    "invalid_partition_attributes",
    "invalid_partition_bounds",
    "invalid_partition_name",
    "invalid_partition_node",
    "invalid_partitions",
    "invalid_prepared_output",
    "invalid_request",
    "invalid_source_image",
    "overlapping_partitions",
    "partition_layout_changed",
    "partition_node_unavailable",
    "private_mount_namespace_unavailable",
    "report_write_failed",
    "root_required",
    "source_check_failed",
    "source_filesystem_damaged",
    "source_filesystem_errors",
    "source_filesystem_not_clean",
    "source_image_changed",
    "source_recovery_failed",
    "source_recovery_incomplete",
    "source_recovery_no_room",
    "source_recovery_unavailable",
    "tool_output_limit",
    "unclassified_recovery_data",
    "unclassified_transcript",
    "unexpected_filesystem_tool",
    "unsafe_session_alias",
    "unsupported_efi_filesystem",
    "unsupported_ext4_features",
    "unsupported_ext4_journal",
    "unsupported_ext4_mount_options",
    "unsupported_filesystem_label",
    "unsupported_gpt",
    "unsupported_partition_layout",
    "unsupported_partition_metadata",
    "unsupported_partition_type",
    "unsupported_root_filesystem",
    "unsupported_swap",
];

const TOOLS: &[&str] = &[
    "blkid",
    "blockdev",
    "dmsetup",
    "dumpe2fs",
    "e2fsck",
    "fsck.vfat",
    "losetup",
    "mkfs.ext4",
    "mkfs.vfat",
    "mkswap",
    "mount",
    "sfdisk",
    "sync",
    "tar",
    "tune2fs",
    "umount",
];

/// What a failed tool's error output said, as the copier reads it.
const CAUSES: &[&str] = &[
    "connection_lost",
    "in_use",
    "invalid_argument",
    "io_error",
    "missing_device",
    "no_space",
    "not_permitted",
    "not_supported",
    "out_of_memory",
    "read_only",
    "short_read",
    "short_write",
    "too_many_inodes",
    "too_small",
];

pub(super) fn code(name: &str) -> &'static str {
    known(CODES, name)
}

pub(super) fn tool(name: &str) -> &'static str {
    known(TOOLS, name)
}

pub(super) fn cause(name: &str) -> &'static str {
    known(CAUSES, name)
}

fn known(names: &'static [&'static str], name: &str) -> &'static str {
    names
        .iter()
        .find(|known| **known == name)
        .copied()
        .unwrap_or(OTHER)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::process::Command;

    use super::*;

    /// Every code the script can refuse with (`require`, `Refused`, `refusal=`, `exits=` and
    /// the literal answers of `main`), with its declared `CODES` and `TOOLS`.
    const SCAN: &str = r#"
import ast, json, sys
tree = ast.parse(open(sys.argv[1]).read())
used, declared = set(), {}
for node in ast.walk(tree):
    if isinstance(node, ast.Call):
        name = getattr(node.func, "id", None)
        if name == "require" and len(node.args) == 2 and isinstance(node.args[1], ast.Constant):
            used.add(node.args[1].value)
        if name == "Refused" and node.args and isinstance(node.args[0], ast.Constant):
            used.add(node.args[0].value)
        for keyword in node.keywords:
            if keyword.arg == "refusal" and isinstance(keyword.value, ast.Constant):
                used.add(keyword.value.value)
            if keyword.arg == "exits" and isinstance(keyword.value, ast.Dict):
                used.update(value.value for value in keyword.value.values)
    if isinstance(node, ast.FunctionDef):
        for argument, default in zip(node.args.kwonlyargs, node.args.kw_defaults):
            if argument.arg == "refusal" and isinstance(default, ast.Constant):
                used.add(default.value)
    if isinstance(node, ast.Dict):
        for key, value in zip(node.keys, node.values):
            if isinstance(key, ast.Constant) and key.value == "error" and isinstance(value, ast.Constant):
                used.add(value.value)
    if isinstance(node, ast.Assign) and len(node.targets) == 1 and getattr(node.targets[0], "id", None) in {"CODES", "TOOLS"}:
        declared[node.targets[0].id] = sorted(ast.literal_eval(node.value.args[0]))
    if isinstance(node, ast.Assign) and len(node.targets) == 1 and getattr(node.targets[0], "id", None) == "CAUSES":
        declared["CAUSES"] = sorted(word for word, _ in ast.literal_eval(node.value))
print(json.dumps({"used": sorted(used), **declared}))
"#;

    #[test]
    fn the_host_knows_exactly_the_names_the_copier_uses() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/cm-archive-copy.py");
        let output = cm_platform::std_child_output(
            Command::new("python3")
                .arg("-I")
                .arg("-c")
                .arg(SCAN)
                .arg(path),
        )
        .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let scanned: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let set = |key: &str| -> BTreeSet<String> {
            serde_json::from_value(scanned[key].clone()).unwrap()
        };
        let host = |names: &[&str]| -> BTreeSet<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        assert_eq!(
            set("used"),
            set("CODES"),
            "every code used is declared, and only those"
        );
        assert_eq!(set("CODES"), host(CODES));
        assert_eq!(set("TOOLS"), host(TOOLS));
        assert_eq!(set("CAUSES"), host(CAUSES));
        assert!(CODES.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(TOOLS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(CAUSES.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn anything_else_reads_as_other() {
        assert_eq!(
            code("unsupported_ext4_features"),
            "unsupported_ext4_features"
        );
        assert_eq!(tool("mkfs.ext4"), "mkfs.ext4");
        assert_eq!(cause("io_error"), "io_error");
        for odd in [
            "",
            "other_code",
            "/home/user/secret",
            "Root_required",
            "a b",
        ] {
            assert_eq!(code(odd), OTHER, "{odd}");
            assert_eq!(tool(odd), OTHER, "{odd}");
            assert_eq!(cause(odd), OTHER, "{odd}");
        }
    }
}
