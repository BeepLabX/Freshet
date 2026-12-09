//! Windows installation boundary for starting the elevation helper.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::OwnedHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr::null_mut;

use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
use windows::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
use windows::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use windows::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, AccessCheck, DACL_SECURITY_INFORMATION, DuplicateToken,
    GENERIC_MAPPING, GROUP_SECURITY_INFORMATION, GetAce, INHERIT_ONLY_ACE, LUID_AND_ATTRIBUTES,
    MapGenericMask, OWNER_SECURITY_INFORMATION, PRIVILEGE_SET, PSECURITY_DESCRIPTOR, PSID,
    SecurityIdentification, TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_ELEVATION_TYPE,
    TOKEN_LINKED_TOKEN, TOKEN_QUERY, TokenElevation, TokenElevationType, TokenElevationTypeFull,
    TokenLinkedToken,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, DELETE, FILE_ALL_ACCESS, FILE_APPEND_DATA,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DELETE_CHILD,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ,
    FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA, GetDriveTypeW, GetFileInformationByHandle,
    OPEN_EXISTING, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};
use windows::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE, MAXIMUM_ALLOWED};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86};
use windows::core::HSTRING;

use super::elevation::{known_folder, own, raw, sid_string, token_info};
use super::{BoxError, ELEVATION_INSTALL_REQUIRED};

const EVERYONE: &str = "S-1-1-0";
const TRUSTED_INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
const DRIVE_FIXED: u32 = 3;
const MAPPING: GENERIC_MAPPING = GENERIC_MAPPING {
    GenericRead: FILE_GENERIC_READ.0,
    GenericWrite: FILE_GENERIC_WRITE.0,
    GenericExecute: FILE_GENERIC_EXECUTE.0,
    GenericAll: FILE_ALL_ACCESS.0,
};

fn trusted(sid: &str) -> bool {
    matches!(sid, "S-1-5-18" | "S-1-5-32-544" | TRUSTED_INSTALLER)
}

fn disk_components(path: &Path) -> Option<(u8, Vec<&OsStr>)> {
    let mut parts = path.components();
    let Component::Prefix(prefix) = parts.next()? else { return None };
    let (Prefix::Disk(disk) | Prefix::VerbatimDisk(disk)) = prefix.kind() else { return None };
    if parts.next()? != Component::RootDir {
        return None;
    }
    let parts = parts.map(|part| {
        let Component::Normal(name) = part else { return None };
        let text = name.as_encoded_bytes();
        (!text.contains(&b':') && !text.ends_with(b".") && !text.ends_with(b" ")).then_some(name)
    }).collect::<Option<_>>()?;
    Some((disk.to_ascii_uppercase(), parts))
}

type FileId = (u32, u32, u32);

fn program_files_root<'a>(exe: &Path, roots: &'a [PathBuf]) -> Option<(&'a Path, usize, u8)> {
    let (disk, parts) = disk_components(exe)?;
    roots.iter().find_map(|root| {
        let (root_disk, prefix) = disk_components(root)?;
        if disk != root_disk || prefix.is_empty() || prefix.len() >= parts.len() {
            return None;
        }
        let same = prefix.iter().zip(&parts).all(|(a, b)| {
            let a: Vec<_> = a.encode_wide().collect();
            let b: Vec<_> = b.encode_wide().collect();
            unsafe { CompareStringOrdinal(&a, &b, true) == CSTR_EQUAL }
        });
        same.then_some((root.as_path(), prefix.len(), disk))
    })
}

#[derive(Clone)]
struct Permission {
    sid: String,
    allow: bool,
    mask: u32,
}

#[derive(Clone)]
struct NodeState {
    attributes: u32,
    file_id: FileId,
    owner: String,
    acl: Vec<Permission>,
    effective: u32,
}

struct LocationCheck<'a> {
    exe: &'a Path,
    roots: &'a [PathBuf],
    fixed_drive: bool,
    known_root: Option<(u32, FileId)>,
    nodes: &'a [NodeState],
}

/// The volume root itself can be neither deleted nor renamed, and its attributes
/// do not redirect anything below it. Only rights that reach Program Files count
/// there: renaming a child, or rewriting the root's own permissions or owner.
/// Machines whose C:\ grants users Modify (not the Windows default) still pass.
const VOLUME_ROOT_MUTATION: u32 = FILE_DELETE_CHILD.0 | WRITE_DAC.0 | WRITE_OWNER.0;

fn mutation_mask(directory: bool, in_program_files: bool) -> u32 {
    let mut mask = DELETE.0 | WRITE_DAC.0 | WRITE_OWNER.0 | FILE_WRITE_ATTRIBUTES.0 | FILE_WRITE_EA.0;
    if directory {
        mask |= FILE_DELETE_CHILD.0;
    }
    // A volume root can permit creating unrelated siblings of Program Files.
    // Deleting or redirecting the checked path is still prohibited there.
    if in_program_files {
        mask |= FILE_WRITE_DATA.0 | FILE_APPEND_DATA.0;
    }
    mask
}

fn protected_access(owner: &str, acl: &[Permission], effective: u32, mutation: u32) -> bool {
    if !trusted(owner) || effective & mutation != 0 {
        return false;
    }
    let mut denied = HashMap::<&str, u32>::new();
    for ace in acl {
        let sid = ace.sid.as_str();
        if ace.allow {
            // A member that can receive this allow also receives any earlier
            // deny for the same SID or Everyone. Other membership is unknown.
            let blocked = denied.get(sid).copied().unwrap_or(0) | denied.get(EVERYONE).copied().unwrap_or(0);
            if !trusted(sid) && ace.mask & mutation & !blocked != 0 {
                return false;
            }
        } else {
            *denied.entry(sid).or_default() |= ace.mask;
        }
    }
    true
}

/// Pure gate decision over an already-inspected path and ancestor chain.
/// `Err(Some(depth))`: the location is right, but users can change that component.
fn evaluate_location(input: &LocationCheck<'_>) -> Result<(), Option<usize>> {
    if !input.fixed_drive {
        return Err(None);
    }
    let Some((_, root_depth, _)) = program_files_root(input.exe, input.roots) else {
        return Err(None);
    };
    let expected_nodes = input.exe.ancestors().count();
    if input.nodes.len() != expected_nodes || expected_nodes <= root_depth + 1 {
        return Err(None);
    }
    let Some((known_attributes, known_id)) = input.known_root else {
        return Err(None);
    };
    if !node_matches(known_attributes, true) {
        return Err(None);
    }
    for (depth, node) in input.nodes.iter().enumerate() {
        let dir = depth + 1 != input.nodes.len();
        if !node_matches(node.attributes, dir) {
            return Err(None);
        }
        if depth == root_depth && node.file_id != known_id {
            return Err(None);
        }
        let mutation = if depth == 0 { VOLUME_ROOT_MUTATION } else { mutation_mask(dir, depth >= root_depth) };
        if !protected_access(&node.owner, &node.acl, node.effective, mutation) {
            return Err(Some(depth));
        }
    }
    Ok(())
}

/// Installed in Program Files, but a folder on the way lets users change it.
#[derive(Debug)]
pub(super) struct UnsafePath(PathBuf);

impl std::fmt::Display for UnsafePath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Freshet은 모든 사용자용으로 설치되어 있지만, {} 폴더의 권한이 Windows 기본값과 달라 일반 사용자도 이 경로를 바꿀 수 있습니다. 그래서 관리자 권한 업데이트를 막았습니다. 이 폴더의 권한을 기본값으로 되돌린 뒤 Freshet을 다시 시작하세요.", self.0.display())
    }
}

impl std::error::Error for UnsafePath {}

fn identification_token(source: &OwnedHandle) -> Result<OwnedHandle, BoxError> {
    let mut duplicate = HANDLE::default();
    unsafe { DuplicateToken(raw(source), SecurityIdentification, &mut duplicate)? };
    own(duplicate)
}

fn ordinary_token() -> Result<Option<OwnedHandle>, BoxError> {
    let mut handle = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut handle)? };
    let token = own(handle)?;
    let source = if token_info::<TOKEN_ELEVATION>(&token, TokenElevation)?.TokenIsElevated == 0 {
        token
    } else if token_info::<TOKEN_ELEVATION_TYPE>(&token, TokenElevationType)? == TokenElevationTypeFull {
        own(token_info::<TOKEN_LINKED_TOKEN>(&token, TokenLinkedToken)?.LinkedToken)?
    } else {
        // There is no split token with UAC disabled. The ACL proof still
        // covers all principals outside the privileged SID allowlist.
        return Ok(None);
    };
    Ok(Some(identification_token(&source)?))
}

struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe { let _ = LocalFree(Some(HLOCAL(self.0.0))); }
    }
}

#[repr(C)]
struct PrivilegeBuffer {
    set: PRIVILEGE_SET,
    extra: [LUID_AND_ATTRIBUTES; 15],
}

fn read_access(handle: &OwnedHandle, token: Option<&OwnedHandle>) -> Result<(String, Vec<Permission>, u32), BoxError> {
    let mut descriptor = Descriptor(PSECURITY_DESCRIPTOR::default());
    let mut owner = PSID::default();
    let mut acl: *mut ACL = null_mut();
    unsafe {
        GetSecurityInfo(raw(handle), SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            Some(&mut owner), None, Some(&mut acl), None, Some(&mut descriptor.0)).ok()?;
    }
    if acl.is_null() {
        return Err(ELEVATION_INSTALL_REQUIRED.into());
    }
    let owner = sid_string(owner)?;
    let mut effective = 0;
    if let Some(token) = token {
        let mut privileges = PrivilegeBuffer {
            set: PRIVILEGE_SET::default(),
            extra: [LUID_AND_ATTRIBUTES::default(); 15],
        };
        let mut size = size_of::<PrivilegeBuffer>() as u32;
        let mut granted = windows::core::BOOL::default();
        unsafe { AccessCheck(descriptor.0, raw(token), MAXIMUM_ALLOWED, &MAPPING, Some(&mut privileges.set), &mut size, &mut effective, &mut granted)? };
        if !granted.as_bool() {
            effective = 0;
        }
    }
    let mut permissions = Vec::new();
    for index in 0..u32::from(unsafe { (*acl).AceCount }) {
        let mut ace = null_mut();
        unsafe { GetAce(acl, index, &mut ace)? };
        let header = unsafe { &*ace.cast::<ACE_HEADER>() };
        if header.AceFlags & INHERIT_ONLY_ACE.0 as u8 != 0 {
            continue;
        }
        let allow = match u32::from(header.AceType) {
            ACCESS_ALLOWED_ACE_TYPE => true,
            ACCESS_DENIED_ACE_TYPE => false,
            _ => return Err(ELEVATION_INSTALL_REQUIRED.into()),
        };
        // The two discretionary ACE types above have the same layout.
        let ace = unsafe { &*ace.cast::<ACCESS_ALLOWED_ACE>() };
        let sid = sid_string(PSID(std::ptr::addr_of!(ace.SidStart).cast_mut().cast()))?;
        let mut mask = ace.Mask;
        unsafe { MapGenericMask(&mut mask, &MAPPING) };
        permissions.push(Permission { sid, allow, mask });
    }
    Ok((owner, permissions, effective))
}

fn open_node(path: &Path, directory: bool) -> Result<(OwnedHandle, BY_HANDLE_FILE_INFORMATION), BoxError> {
    let share = if directory {
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
    } else {
        FILE_SHARE_READ
    };
    let handle = own(unsafe {
        CreateFileW(&HSTRING::from(path.as_os_str()), READ_CONTROL.0 | FILE_READ_ATTRIBUTES.0,
            share, None, OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, None)?
    })?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(raw(&handle), &mut info)? };
    Ok((handle, info))
}

fn node_matches(attributes: u32, directory: bool) -> bool {
    attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
        && (attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0) == directory
}

fn file_id(info: &BY_HANDLE_FILE_INFORMATION) -> FileId {
    (info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow)
}

pub(super) struct ProtectedExe {
    exe: PathBuf,
    _guards: Vec<OwnedHandle>,
}

impl ProtectedExe {
    pub(super) fn current() -> Result<Self, BoxError> {
        let roots: Vec<_> = [FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86]
            .iter().filter_map(|id| known_folder(id).ok()).map(PathBuf::from).collect();
        std::env::current_exe().map_err(BoxError::from).and_then(|exe| Self::open(exe, &roots))
            .map_err(|e| if e.is::<UnsafePath>() { e } else { ELEVATION_INSTALL_REQUIRED.into() })
    }

    fn open(exe: PathBuf, roots: &[PathBuf]) -> Result<Self, BoxError> {
        let (root, _, disk) = program_files_root(&exe, roots).ok_or(ELEVATION_INSTALL_REQUIRED)?;
        let drive = HSTRING::from(format!("{}:\\", disk as char));
        let fixed_drive = unsafe { GetDriveTypeW(&drive) } == DRIVE_FIXED;
        if !fixed_drive {
            return Err(ELEVATION_INSTALL_REQUIRED.into());
        }
        // Case folding must still refer to the actual Known Folder object.
        let (_, known) = open_node(root, true)?;
        let token = ordinary_token()?;
        let mut chain: Vec<_> = exe.ancestors().collect();
        chain.reverse();
        let mut guards = Vec::with_capacity(chain.len());
        let mut nodes = Vec::with_capacity(chain.len());
        for (depth, path) in chain.iter().enumerate() {
            let dir = depth + 1 != chain.len();
            let (handle, info) = open_node(path, dir)?;
            let (owner, acl, effective) = read_access(&handle, token.as_ref())?;
            nodes.push(NodeState {
                attributes: info.dwFileAttributes,
                file_id: file_id(&info),
                owner,
                acl,
                effective,
            });
            guards.push(handle);
        }
        let check = LocationCheck {
            exe: &exe,
            roots,
            fixed_drive,
            known_root: Some((known.dwFileAttributes, file_id(&known))),
            nodes: &nodes,
        };
        match evaluate_location(&check) {
            Ok(()) => {}
            Err(Some(depth)) => return Err(UnsafePath(chain[depth].to_path_buf()).into()),
            Err(None) => return Err(ELEVATION_INSTALL_REQUIRED.into()),
        }
        Ok(Self { exe, _guards: guards })
    }
}

pub(super) fn launch_checked<T>(protected: Result<ProtectedExe, BoxError>, launch: impl FnOnce(&Path) -> Result<T, BoxError>) -> Result<T, BoxError> {
    let protected = protected?;
    // The checked components stay open through the Windows approval and the launch.
    launch(&protected.exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEM: &str = "S-1-5-18";
    const ADMINS: &str = "S-1-5-32-544";
    const USERS: &str = "S-1-5-32-545";
    const AUTHENTICATED_USERS: &str = "S-1-5-11";
    const OTHER_USER: &str = "S-1-5-21-100-200-300-1001";

    fn ace(sid: &str, allow: bool, mask: u32) -> Permission {
        Permission { sid: sid.into(), allow, mask }
    }

    fn read_only_acl() -> Vec<Permission> {
        vec![
            ace(TRUSTED_INSTALLER, true, FILE_ALL_ACCESS.0),
            ace(SYSTEM, true, FILE_ALL_ACCESS.0),
            ace(ADMINS, true, FILE_ALL_ACCESS.0),
            ace(USERS, true, FILE_GENERIC_READ.0 | FILE_GENERIC_EXECUTE.0),
        ]
    }

    fn protected_chain() -> Vec<NodeState> {
        let mut volume_acl = read_only_acl();
        // Standard Windows volume root permits creating sibling folders, not altering Program Files.
        volume_acl.push(ace(AUTHENTICATED_USERS, true, FILE_APPEND_DATA.0));
        vec![
            NodeState {
                attributes: FILE_ATTRIBUTE_DIRECTORY.0,
                file_id: (1, 0, 1),
                owner: TRUSTED_INSTALLER.into(),
                acl: volume_acl,
                effective: FILE_GENERIC_READ.0 | FILE_GENERIC_EXECUTE.0 | FILE_APPEND_DATA.0,
            },
            NodeState {
                attributes: FILE_ATTRIBUTE_DIRECTORY.0,
                file_id: (1, 0, 2),
                owner: TRUSTED_INSTALLER.into(),
                acl: read_only_acl(),
                effective: FILE_GENERIC_READ.0 | FILE_GENERIC_EXECUTE.0,
            },
            NodeState {
                attributes: FILE_ATTRIBUTE_DIRECTORY.0,
                file_id: (1, 0, 3),
                owner: ADMINS.into(),
                acl: read_only_acl(),
                effective: FILE_GENERIC_READ.0 | FILE_GENERIC_EXECUTE.0,
            },
            NodeState {
                attributes: 0,
                file_id: (1, 0, 4),
                owner: ADMINS.into(),
                acl: read_only_acl(),
                effective: FILE_GENERIC_READ.0 | FILE_GENERIC_EXECUTE.0,
            },
        ]
    }

    #[test]
    fn program_files_read_only_install_is_allowed() {
        let roots = [PathBuf::from(r"C:\Program Files"), PathBuf::from(r"C:\Program Files (x86)")];
        let nodes = protected_chain();
        for exe in [r"C:\Program Files\Freshet\Freshet.exe", r"C:\Program Files (x86)\Freshet\Freshet.exe"] {
            let check = LocationCheck {
                exe: Path::new(exe),
                roots: &roots,
                fixed_drive: true,
                known_root: Some((FILE_ATTRIBUTE_DIRECTORY.0, (1, 0, 2))),
                nodes: &nodes,
            };
            assert!(evaluate_location(&check).is_ok(), "{exe}");
        }
        let non_fixed = LocationCheck {
            exe: Path::new(r"C:\Program Files\Freshet\Freshet.exe"),
            roots: &roots,
            fixed_drive: false,
            known_root: Some((FILE_ATTRIBUTE_DIRECTORY.0, (1, 0, 2))),
            nodes: &nodes,
        };
        assert!(evaluate_location(&non_fixed).is_err());
        let wrong_root_id = LocationCheck {
            exe: Path::new(r"C:\Program Files\Freshet\Freshet.exe"),
            roots: &roots,
            fixed_drive: true,
            known_root: Some((FILE_ATTRIBUTE_DIRECTORY.0, (1, 0, 999))),
            nodes: &nodes,
        };
        assert!(evaluate_location(&wrong_root_id).is_err());
    }

    #[test]
    fn user_folder_install_is_rejected() {
        let roots = [PathBuf::from(r"C:\Program Files"), PathBuf::from(r"C:\Program Files (x86)")];
        let exe = Path::new(r"C:\Users\June\AppData\Local\BeepLabX.Freshet\Freshet.exe");
        let mut nodes = Vec::new();
        for (depth, _) in exe.ancestors().enumerate() {
            let dir = depth != 0;
            nodes.push(NodeState {
                attributes: if dir { FILE_ATTRIBUTE_DIRECTORY.0 } else { 0 },
                file_id: (1, 0, depth as u32),
                owner: ADMINS.into(),
                acl: read_only_acl(),
                effective: FILE_GENERIC_READ.0 | FILE_GENERIC_EXECUTE.0,
            });
        }
        nodes.reverse();
        let check = LocationCheck {
            exe,
            roots: &roots,
            fixed_drive: true,
            known_root: Some((FILE_ATTRIBUTE_DIRECTORY.0, (1, 0, 2))),
            nodes: &nodes,
        };
        assert!(evaluate_location(&check).is_err());
    }

    #[test]
    fn writable_program_files_subfolder_or_exe_is_rejected() {
        let roots = [PathBuf::from(r"C:\Program Files")];
        let exe = Path::new(r"C:\Program Files\Freshet\Freshet.exe");

        for right in [FILE_WRITE_DATA.0, FILE_APPEND_DATA.0, DELETE.0, FILE_DELETE_CHILD.0, WRITE_DAC.0, WRITE_OWNER.0, FILE_WRITE_ATTRIBUTES.0] {
            let mut nodes = protected_chain();
            nodes[2].acl.push(ace(USERS, true, right));
            let check = LocationCheck { exe, roots: &roots, fixed_drive: true, known_root: Some((FILE_ATTRIBUTE_DIRECTORY.0, (1, 0, 2))), nodes: &nodes };
            assert!(evaluate_location(&check).is_err(), "subfolder ACE right 0x{right:x}");

            let mut effective_nodes = protected_chain();
            effective_nodes[2].effective |= right;
            let check = LocationCheck { exe, roots: &roots, fixed_drive: true, known_root: Some((FILE_ATTRIBUTE_DIRECTORY.0, (1, 0, 2))), nodes: &effective_nodes };
            assert!(evaluate_location(&check).is_err(), "subfolder effective right 0x{right:x}");
        }

        let mut user_owned_subfolder = protected_chain();
        user_owned_subfolder[2].owner = OTHER_USER.into();
        let check = LocationCheck { exe, roots: &roots, fixed_drive: true, known_root: Some((FILE_ATTRIBUTE_DIRECTORY.0, (1, 0, 2))), nodes: &user_owned_subfolder };
        assert!(evaluate_location(&check).is_err());

        let mut writable_exe = protected_chain();
        writable_exe[3].effective |= DELETE.0;
        let check = LocationCheck { exe, roots: &roots, fixed_drive: true, known_root: Some((FILE_ATTRIBUTE_DIRECTORY.0, (1, 0, 2))), nodes: &writable_exe };
        assert!(evaluate_location(&check).is_err());
    }

    #[test]
    fn volume_root_counts_only_rights_that_reach_program_files() {
        let roots = [PathBuf::from(r"C:\Program Files")];
        let exe = Path::new(r"C:\Program Files\Freshet\Freshet.exe");
        let check = |nodes: &[NodeState]| evaluate_location(&LocationCheck { exe, roots: &roots, fixed_drive: true, known_root: Some((FILE_ATTRIBUTE_DIRECTORY.0, (1, 0, 2))), nodes });

        // Seen on a real machine: C:\ granting Authenticated Users Modify instead of
        // the default "create folders". It cannot rename or re-permission Program Files.
        let modify = 0x1301bf;
        let mut nodes = protected_chain();
        nodes[0].acl.push(ace(AUTHENTICATED_USERS, true, modify));
        nodes[0].effective |= modify;
        assert_eq!(check(&nodes), Ok(()));

        // The same machine also had full control for a deleted account: still refused,
        // and the volume root is named as the reason.
        for right in [FILE_DELETE_CHILD.0, WRITE_DAC.0, WRITE_OWNER.0] {
            let mut nodes = protected_chain();
            nodes[0].acl.push(ace(OTHER_USER, true, right));
            assert_eq!(check(&nodes), Err(Some(0)), "volume root ACE right 0x{right:x}");
            let mut nodes = protected_chain();
            nodes[0].effective |= right;
            assert_eq!(check(&nodes), Err(Some(0)), "volume root effective right 0x{right:x}");
        }
        let mut nodes = protected_chain();
        nodes[0].owner = OTHER_USER.into();
        assert_eq!(check(&nodes), Err(Some(0)));

        // Below the root nothing changed, and the failing folder is reported.
        let mut nodes = protected_chain();
        nodes[2].acl.push(ace(USERS, true, DELETE.0));
        assert_eq!(check(&nodes), Err(Some(2)));
        assert!(UnsafePath(PathBuf::from(r"C:\")).to_string().contains(r"C:\ 폴더의 권한"));
    }

    #[test]
    fn reparse_point_anywhere_in_chain_is_rejected() {
        let roots = [PathBuf::from(r"C:\Program Files")];
        let exe = Path::new(r"C:\Program Files\Freshet\Freshet.exe");

        for index in 0..4 {
            let mut nodes = protected_chain();
            nodes[index].attributes |= FILE_ATTRIBUTE_REPARSE_POINT.0;
            let check = LocationCheck { exe, roots: &roots, fixed_drive: true, known_root: Some((FILE_ATTRIBUTE_DIRECTORY.0, (1, 0, 2))), nodes: &nodes };
            assert!(evaluate_location(&check).is_err(), "reparse at depth {index}");
        }
        let nodes = protected_chain();
        let reparse_known_root = LocationCheck {
            exe,
            roots: &roots,
            fixed_drive: true,
            known_root: Some((FILE_ATTRIBUTE_DIRECTORY.0 | FILE_ATTRIBUTE_REPARSE_POINT.0, (1, 0, 2))),
            nodes: &nodes,
        };
        assert!(evaluate_location(&reparse_known_root).is_err());
    }

    #[test]
    fn program_files_boundary_requires_a_child_and_a_local_path() {
        let roots = [PathBuf::from(r"C:\Program Files"), PathBuf::from(r"C:\Program Files (x86)")];
        assert_eq!(program_files_root(Path::new(r"c:\program files\Freshet\Freshet.exe"), &roots), Some((roots[0].as_path(), 1, b'C')));
        assert_eq!(program_files_root(Path::new(r"C:\Program Files (x86)\Freshet.exe"), &roots), Some((roots[1].as_path(), 1, b'C')));
        for unsafe_path in [
            r"C:\Users\June\Freshet.exe",
            r"C:\Program Files",
            r"C:\Program Files Other\Freshet.exe",
            r"C:\Program Files\..\Freshet.exe",
            r"C:\Program Files\Freshet.exe:stream",
            r"\\host\share\Program Files\Freshet.exe",
        ] {
            assert!(program_files_root(Path::new(unsafe_path), &roots).is_none(), "{unsafe_path}");
        }
    }

    #[test]
    fn effective_permissions_require_a_protected_owner_and_ancestors() {
        let file = mutation_mask(false, true);
        let directory = mutation_mask(true, true);
        let stock = [ace(SYSTEM, true, FILE_ALL_ACCESS.0), ace(USERS, true, FILE_GENERIC_READ.0 | FILE_GENERIC_EXECUTE.0)];
        assert!(protected_access(SYSTEM, &stock, FILE_GENERIC_READ.0, file));
        assert!(protected_access(TRUSTED_INSTALLER, &stock, FILE_GENERIC_EXECUTE.0, directory));
        assert!(!protected_access(OTHER_USER, &stock, 0, directory));
        assert!(!protected_access(SYSTEM, &stock, DELETE.0, file));
        for mask in [FILE_WRITE_DATA.0, FILE_APPEND_DATA.0, FILE_DELETE_CHILD.0, WRITE_DAC.0, WRITE_OWNER.0, FILE_WRITE_ATTRIBUTES.0] {
            assert!(!protected_access(SYSTEM, &[ace(OTHER_USER, true, mask)], 0, directory));
        }

        let blocked = [ace(USERS, false, directory), ace(USERS, true, directory)];
        assert!(protected_access(SYSTEM, &blocked, 0, directory));
        let granted_first = [ace(USERS, true, directory), ace(USERS, false, directory)];
        assert!(!protected_access(SYSTEM, &granted_first, 0, directory));
        let unrelated_root_writes = [ace(EVERYONE, true, FILE_APPEND_DATA.0)];
        assert!(protected_access(TRUSTED_INSTALLER, &unrelated_root_writes, 0, mutation_mask(true, false)));
    }

    #[test]
    fn any_reparse_component_blocks_the_path() {
        assert!(node_matches(FILE_ATTRIBUTE_DIRECTORY.0, true));
        assert!(node_matches(0, false));
        assert!(!node_matches(FILE_ATTRIBUTE_DIRECTORY.0 | FILE_ATTRIBUTE_REPARSE_POINT.0, true));
        assert!(!node_matches(FILE_ATTRIBUTE_REPARSE_POINT.0, false));
    }

    #[test]
    fn unprotected_installation_never_calls_the_launch_operation() {
        let roots = [PathBuf::from(r"C:\Program Files")];
        let user_build = ProtectedExe::open(PathBuf::from(r"C:\Users\June\Freshet.exe"), &roots);
        let result: Result<(), BoxError> = launch_checked(user_build, |_| panic!("runas on an unprotected path"));
        assert_eq!(result.unwrap_err().to_string(), ELEVATION_INSTALL_REQUIRED);
    }

    #[test]
    fn local_reference_path_probe() {
        assert!(ProtectedExe::current().is_err(), "dev/test build outside Program Files must be rejected");
        let root = PathBuf::from(known_folder(&FOLDERID_ProgramFiles).unwrap());
        let candidates = [
            r"Windows Defender\MpCmdRun.exe",
            r"Internet Explorer\iexplore.exe",
            r"Windows Media Player\wmplayer.exe",
            r"PowerShell\7\pwsh.exe",
        ];
        let exe = candidates.iter().map(|rel| root.join(rel)).find(|path| path.is_file())
            .expect("expected at least one standard Windows executable in Program Files");
        ProtectedExe::open(exe, &[root]).map(|_| ()).unwrap();
    }

    #[test]
    fn linked_token_duplicates_at_identification_level_for_access_check() {
        use windows::Win32::Security::TokenElevationTypeDefault;

        let mut handle = HANDLE::default();
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut handle).unwrap() };
        let token = own(handle).unwrap();
        if token_info::<TOKEN_ELEVATION_TYPE>(&token, TokenElevationType).unwrap() == TokenElevationTypeDefault {
            return;
        }
        let linked = own(token_info::<TOKEN_LINKED_TOKEN>(&token, TokenLinkedToken).unwrap().LinkedToken).unwrap();
        let check_token = identification_token(&linked).unwrap();
        let root = PathBuf::from(known_folder(&FOLDERID_ProgramFiles).unwrap());
        let (dir, _) = open_node(&root, true).unwrap();
        let (_, _, effective) = read_access(&dir, Some(&check_token)).unwrap();
        assert_ne!(effective, 0);
    }
}
