//! Where this computer has its folders.

use std::env;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows::core::GUID;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_CameraRoll, FOLDERID_Contacts, FOLDERID_Desktop, FOLDERID_Documents,
    FOLDERID_Downloads, FOLDERID_Favorites, FOLDERID_Links, FOLDERID_LocalAppData,
    FOLDERID_LocalAppDataLow, FOLDERID_LocalDocuments, FOLDERID_LocalDownloads,
    FOLDERID_LocalMusic, FOLDERID_LocalPictures, FOLDERID_LocalVideos, FOLDERID_Music,
    FOLDERID_Objects3D, FOLDERID_OneDrive, FOLDERID_Pictures, FOLDERID_Profile,
    FOLDERID_ProgramData, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX64,
    FOLDERID_ProgramFilesX86, FOLDERID_Public, FOLDERID_PublicDesktop, FOLDERID_PublicDocuments,
    FOLDERID_PublicDownloads, FOLDERID_PublicMusic, FOLDERID_PublicPictures, FOLDERID_PublicVideos,
    FOLDERID_RoamingAppData, FOLDERID_SavedGames, FOLDERID_SavedPictures, FOLDERID_SavedSearches,
    FOLDERID_Screenshots, FOLDERID_UserProfiles, FOLDERID_Videos, FOLDERID_Windows,
    SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY,
};

mod synced;

use super::{Parts, Places};
use crate::desktop::real_path;

/// Everything Windows and the environment name, and the usual place as well where they name nothing. One place too many
/// does no harm.
pub(super) fn of_this_computer() -> Places {
    let mut windows = known(&[FOLDERID_Windows]);
    windows.extend(from_env(&["SystemRoot", "windir"]));
    or_usual(&mut windows, || vec![r"C:\Windows".into()]);
    let drive = windows[0].ancestors().last().unwrap_or(Path::new(r"C:\"));
    let on_drive = |names: &[&str]| names.iter().map(|name| drive.join(name)).collect();

    let mut programs = known(&[
        FOLDERID_ProgramFiles,
        FOLDERID_ProgramFilesX64,
        FOLDERID_ProgramFilesX86,
    ]);
    programs.extend(from_env(&[
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
    ]));
    or_usual(&mut programs, || {
        on_drive(&["Program Files", "Program Files (x86)"])
    });

    let mut program_data = known(&[FOLDERID_ProgramData]);
    program_data.extend(from_env(&["ProgramData"]));
    or_usual(&mut program_data, || on_drive(&["ProgramData"]));
    // Each for itself: any of them may have been moved, by Windows' settings or with a link.
    let mut local = known(&[FOLDERID_LocalAppData]);
    local.extend(from_env(&["LOCALAPPDATA"]));
    let mut local_low = known(&[FOLDERID_LocalAppDataLow]);
    let mut roaming = known(&[FOLDERID_RoamingAppData]);
    roaming.extend(from_env(&["APPDATA"]));
    let mut temp = from_env(&["TEMP", "TMP"]);
    temp.extend(local.iter().map(|local| local.join("Temp")));

    let mut profile = known(&[FOLDERID_Profile]);
    profile.extend(from_env(&["USERPROFILE"]));
    let mut profiles = known(&[FOLDERID_UserProfiles]);
    or_usual(&mut profiles, || on_drive(&["Users"]));

    let mut personal = known(&[
        FOLDERID_Desktop,
        FOLDERID_Documents,
        FOLDERID_Downloads,
        FOLDERID_Pictures,
        FOLDERID_Music,
        FOLDERID_Videos,
        FOLDERID_OneDrive,
        FOLDERID_SavedGames,
        FOLDERID_Contacts,
        FOLDERID_Links,
        FOLDERID_Favorites,
        FOLDERID_SavedSearches,
        FOLDERID_Objects3D,
        FOLDERID_CameraRoll,
        FOLDERID_SavedPictures,
        FOLDERID_Screenshots,
        // What stays on this computer when OneDrive has the others.
        FOLDERID_LocalDocuments,
        FOLDERID_LocalDownloads,
        FOLDERID_LocalMusic,
        FOLDERID_LocalPictures,
        FOLDERID_LocalVideos,
        FOLDERID_Public,
        FOLDERID_PublicDesktop,
        FOLDERID_PublicDocuments,
        FOLDERID_PublicDownloads,
        FOLDERID_PublicMusic,
        FOLDERID_PublicPictures,
        FOLDERID_PublicVideos,
    ]);
    personal.extend(from_env(&[
        "OneDrive",
        "OneDriveConsumer",
        "OneDriveCommercial",
    ]));
    personal.extend(synced::folders());
    if let Some(profile) = profile.first() {
        let usual = [
            "Desktop",
            "Documents",
            "Downloads",
            "Pictures",
            "Music",
            "Videos",
        ];
        personal.extend(usual.map(|name| profile.join(name)));
    }

    for places in [
        &mut windows,
        &mut programs,
        &mut program_data,
        &mut local,
        &mut local_low,
        &mut roaming,
        &mut temp,
        &mut profile,
        &mut profiles,
        &mut personal,
    ] {
        add_real(places);
    }
    // There is room for one of each: the real one, which `add_real` put last. The others are at least kept themselves.
    let profile = last_of(profile, &mut personal);
    let profiles = last_of(profiles, &mut personal);
    let mut own = own(&local);
    add_real(&mut own);
    Places {
        windows,
        programs,
        program_data,
        local,
        local_low,
        roaming,
        temp,
        profiles,
        profile,
        personal,
        own,
    }
}

/// The folder this program runs from, the folder of FinalTools it is in, and where those usually are.
fn own(local: &[PathBuf]) -> Vec<PathBuf> {
    let mut own = Vec::new();
    if let Ok(program) = env::current_exe() {
        own.extend(around(&program));
    }
    for local in local {
        // `launcher` in it has the plug-ins and their data.
        own.push(local.join("FinalTools"));
        own.push(local.join(r"Programs\FinalTools"));
    }
    own
}

/// The program's folder, `FinalTools` above it, and the folder that has `plugins`: beside it are the plug-ins' data.
fn around(program: &Path) -> Vec<PathBuf> {
    let named = |folder: &Path, name: &str| {
        let own = folder.file_name();
        own.is_some_and(|own| own.eq_ignore_ascii_case(name))
    };
    let folder = program.parent();
    let above = |name| program.ancestors().skip(1).find(|f| named(f, name));
    let data = above("plugins").and_then(Path::parent);
    let found = [folder, above("FinalTools"), data];
    found.into_iter().flatten().map(Path::to_owned).collect()
}

fn known(ids: &[GUID]) -> Vec<PathBuf> {
    ids.iter().filter_map(known_folder).collect()
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: the name is read before it is freed, and freed once.
    unsafe {
        // Not verified: a folder on a drive that is away counts too, and nothing waits for it.
        let name = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
        let path = PathBuf::from(OsString::from_wide(name.as_wide()));
        CoTaskMemFree(Some(name.0.cast()));
        Some(path)
    }
}

fn from_env(names: &[&str]) -> Vec<PathBuf> {
    let set = names.iter().filter_map(env::var_os).map(PathBuf::from);
    set.filter(|path| Parts::of(path).is_ok()).collect()
}

fn or_usual(places: &mut Vec<PathBuf>, usual: impl FnOnce() -> Vec<PathBuf>) {
    if places.is_empty() {
        *places = usual();
    }
}

/// Where the places lead to, after them: the answer is about real paths, and a place may be a link or have a short name.
fn add_real(places: &mut Vec<PathBuf>) {
    // Windows and the environment mostly say the same.
    let mut once: Vec<PathBuf> = Vec::new();
    for place in places.drain(..) {
        if !once.contains(&place) {
            once.push(place);
        }
    }
    // Backwards, so that the first place's comes last.
    let real: Vec<PathBuf> = once.iter().rev().filter_map(|at| real_path(at)).collect();
    places.extend(once);
    places.extend(real);
}

fn last_of(mut places: Vec<PathBuf>, personal: &mut Vec<PathBuf>) -> Option<PathBuf> {
    let last = places.pop();
    personal.extend(places);
    last
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::{verdict, Verdict};

    #[test]
    fn the_program_s_folders_are_found_around_it() {
        let paths = |program: &str| around(Path::new(program));
        assert_eq!(
            paths(r"C:\Users\me\AppData\Local\FinalTools\launcher\plugins\disk-space\p.exe"),
            [
                r"C:\Users\me\AppData\Local\FinalTools\launcher\plugins\disk-space",
                r"C:\Users\me\AppData\Local\FinalTools",
                r"C:\Users\me\AppData\Local\FinalTools\launcher",
            ]
            .map(PathBuf::from)
        );
        assert_eq!(paths(r"D:\x\p.exe"), [PathBuf::from(r"D:\x")]);
    }

    /// Nothing is touched: the rules are asked about this computer's own folders.
    #[test]
    fn this_computer_s_folders_are_protected() {
        let places = Places::of_this_computer();
        let never = |path: PathBuf| {
            let told = verdict(&path, &places);
            assert!(matches!(told, Verdict::Never(_)), "{path:?}: {told:?}");
        };
        never(env::var_os("SystemRoot").unwrap().into());
        let home = PathBuf::from(env::var_os("USERPROFILE").unwrap());
        for name in ["", "AppData", "Desktop", "Documents"] {
            never(home.join(name));
        }
        for name in ["LOCALAPPDATA", "APPDATA", "TEMP"] {
            let at = PathBuf::from(env::var_os(name).unwrap());
            never(real_path(&at).unwrap());
            never(at);
        }
        let roaming = PathBuf::from(env::var_os("APPDATA").unwrap());
        never(roaming.join(r"Microsoft\Protect"));
        never(home.parent().unwrap().to_owned());
        never(env::var_os("ProgramFiles").unwrap().into());
        never(env::var_os("ProgramData").unwrap().into());
        never(env::current_exe().unwrap());
        // And what is only the person's is not.
        let file = home.join(r"Downloads\a.zip");
        let told = verdict(&file, &places);
        assert!(!matches!(told, Verdict::Never(_)), "{told:?}");
    }
}
