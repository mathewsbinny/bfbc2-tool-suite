//! The asset viewer in the asset browser's Asset preview (round AV-CORE, task ASSET-VIEWER): its state - the asset
//! open, the second source of compare mode, the panel tab, the texture panel's channel and level - and the reading
//! on worker threads. The panels and their checks are [`bc2_convert::assetview`]'s (the same `bfbc2 assetview` gives
//! as JSON); the drawing is `app/assetviewui.rs`.
//!
//! An asset opens three ways: it follows the preview's mesh (the level of detail shown), a texture picked in the
//! preview's materials list, or a name or file typed in the viewer's Open box (any asset of the game copy by name, or
//! a modder's file). Compare mode reads a second source the same way, or the game copy's asset of the same file name
//! (the stock asset a mod replaces).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bc2_convert::assetview::texture::{ChannelView, Decoded};
use bc2_convert::assetview::{self, AssetKind, Origin, PanelId, Report, Source, load};

use crate::task::Task;

pub mod apt;

/// The tab shown in the Asset preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Tab {
    /// The mesh preview's picture (round GR3).
    #[default]
    Preview,
    /// One of the viewer's panels.
    Panel(PanelId),
    /// The Menus & HUD (APT) panel (round AV-P17): a menu movie's timeline, characters, code and engine asks.
    Apt,
    /// The Level & bundle inspector (round AV-P18): a level's wiring into the game copy.
    Level,
}

/// Which source a read is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Asset,
    Against,
}

/// What a read gives.
type Read = Result<Source, String>;

/// The viewer's state (see the module).
#[derive(Default)]
pub struct Viewer {
    /// The Menus & HUD (APT) panel's state (a menu movie open).
    pub apt: apt::AptPanel,
    /// The Level & bundle inspector (a level bundle, level folder or map export folder open).
    pub level_check: Option<crate::levelcheck_view::LevelCheckView>,
    /// The tab shown.
    pub tab: Tab,
    /// The asset open.
    pub source: Option<Arc<Source>>,
    /// The asset follows the preview's mesh (its key: the `MeshData` name read).
    pub follows: Option<String>,
    /// Compare mode is on.
    pub compare: bool,
    /// The second source.
    pub against: Option<Arc<Source>>,
    /// The Open box's text.
    pub open_text: String,
    /// Compare mode's box.
    pub against_text: String,
    /// The texture panel's channel view.
    pub channel: Option<ChannelView>,
    /// The texture panel's mip level.
    pub level: usize,
    /// The last read's error or note.
    pub status: String,
    /// Bumped when a source changes (the panels' pictures redraw).
    pub revision: u64,
    reading: Vec<(Slot, Task<Read>)>,
    reports: Vec<(PanelId, Report)>,
    decoded: [Option<Arc<Result<Decoded, String>>>; 2],
}

impl std::fmt::Debug for Viewer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Viewer")
            .field("tab", &self.tab)
            .field("source", &self.source.as_ref().map(|s| &s.name))
            .field("against", &self.against.as_ref().map(|s| &s.name))
            .finish_non_exhaustive()
    }
}

/// Reads an asset: a file when `what` is one on disk, else a name in the game copy (its index read once per process).
///
/// # Errors
/// The file does not read, there is no game copy, or the name is not in its bundles (in plain words).
pub fn read(root: Option<&Path>, what: &str) -> Read {
    let what = what.trim().trim_matches('"');
    if what.is_empty() {
        return Err("type an asset's name or a file's path first".into());
    }
    let p = Path::new(what);
    if p.is_file() {
        return load::from_file(p, None);
    }
    if p.is_absolute() || what.contains(":\\") {
        return Err(format!("{what}: no such file"));
    }
    let root = root.ok_or("no game copy (Project OPFOR BFBC2 not found): only files can be opened")?;
    let ix = crate::preview::index(root)?;
    load::from_index(&ix, what)
}

/// The game copy's asset whose name ends with a file's name (the stock asset a modder's file replaces), read.
///
/// # Errors
/// No game copy, or none of its assets has that file name.
pub fn read_stock_twin(root: Option<&Path>, file: &Path) -> Read {
    let root = root.ok_or("no game copy (Project OPFOR BFBC2 not found)")?;
    let ix = crate::preview::index(root)?;
    let leaf = file
        .file_name()
        .map(|f| f.to_string_lossy().to_lowercase())
        .ok_or("the file has no name")?;
    let hit = ix
        .rows()
        .find(|(k, _, _)| k.rsplit('/').next() == Some(leaf.as_str()))
        .map(|(_, _, n)| n.to_owned())
        .ok_or_else(|| format!("no asset of the game copy is named {leaf}"))?;
    load::from_index(&ix, &hit)
}

impl Viewer {
    /// The panels of the asset open (a mesh's when none is open yet).
    #[must_use]
    pub fn panels(&self) -> Vec<PanelId> {
        assetview::panels_for(self.source.as_ref().map_or(AssetKind::Mesh, |s| s.kind))
    }

    /// The asset open is a menu movie: the APT panel is among its tabs.
    #[must_use]
    pub fn has_apt(&self) -> bool {
        self.source.as_ref().is_some_and(|s| s.kind == AssetKind::Movie)
    }

    /// The tab an asset opens on: the APT panel for a menu movie, else its first panel.
    #[must_use]
    pub fn first_tab(&self) -> Tab {
        if self.has_apt() {
            Tab::Apt
        } else {
            self.panels().first().map_or(Tab::Preview, |p| Tab::Panel(*p))
        }
    }

    fn start(&mut self, slot: Slot, what: &str, body: impl FnOnce() -> Read + Send + 'static) {
        self.reading.retain(|(s, _)| *s != slot);
        self.reading.push((slot, Task::spawn_value(what, body)));
        self.status.clear();
    }

    /// Opens an asset (a name of the game copy or a file) and shows its first panel.
    pub fn open(&mut self, root: Option<PathBuf>, what: &str) {
        if self.open_level(root.as_deref(), what) {
            return;
        }
        let what = what.to_owned();
        self.follows = None;
        self.start(Slot::Asset, "Reading an asset", move || read(root.as_deref(), &what));
    }

    /// A level (bundle, folder or map export's folder) opens on the Level & bundle inspector (AV-P18's view, which
    /// owns its state and worker); whether `what` was one.
    pub fn open_level(&mut self, root: Option<&Path>, what: &str) -> bool {
        let path = Path::new(what.trim().trim_matches('"'));
        let (Some(root), Some(level)) = (root, crate::levelcheck_view::LevelCheckView::handles(path)) else {
            return false;
        };
        let mut view = crate::levelcheck_view::LevelCheckView::new(root, &level);
        if path.is_dir() && path.join("level-00.fbrb").is_file() {
            view.stage = None;
        } else if path.is_dir() {
            view.stage = Some(path.to_path_buf());
        }
        self.level_check = Some(view);
        self.follows = None;
        self.tab = Tab::Level;
        self.status.clear();
        true
    }

    /// Opens the `MeshData` the preview shows (when it is not already the one open).
    pub fn follow(&mut self, root: Option<PathBuf>, mesh: &str, lod: usize) {
        if self.tab == Tab::Level {
            return; // the level inspector is open: the preview's mesh does not take the viewer over
        }
        let key = format!("{mesh}_lod{lod}_data.res");
        if self.follows.as_deref() == Some(key.as_str()) {
            return;
        }
        if self.source.is_some() && self.follows.is_none() {
            return; // an asset opened by hand stays until the preview's mesh is asked for again
        }
        self.follows = Some(key.clone());
        self.start(Slot::Asset, "Reading the mesh", move || read(root.as_deref(), &key));
    }

    /// Lets the viewer follow the preview's mesh again (after an asset opened by hand).
    pub fn follow_preview(&mut self) {
        self.source = None;
        self.follows = None;
        self.changed();
    }

    /// An asset opened by hand is shown (not the preview's mesh).
    #[must_use]
    pub fn opened_by_hand(&self) -> bool {
        self.source.is_some() && self.follows.is_none()
    }

    /// Reads the second source (compare mode).
    pub fn open_against(&mut self, root: Option<PathBuf>, what: &str) {
        let what = what.to_owned();
        self.compare = true;
        self.start(Slot::Against, "Reading the second source", move || {
            read(root.as_deref(), &what)
        });
    }

    /// Reads the game copy's asset of the open file's name as the second source (a mod's stock asset).
    pub fn open_stock_twin(&mut self, root: Option<PathBuf>) {
        let Some(Origin::File(f)) = self.source.as_ref().map(|s| s.origin.clone()) else {
            self.status = "the asset open is the game copy's own: pick a file to compare with instead".into();
            return;
        };
        self.compare = true;
        self.start(Slot::Against, "Reading the stock asset", move || {
            read_stock_twin(root.as_deref(), &f)
        });
    }

    /// Sets the asset open (no reading: a test's, or one read elsewhere).
    pub fn set_source(&mut self, src: Source) {
        if src.kind == AssetKind::Movie {
            match bc2_menu::common::parse_bigf(&src.bytes, &src.name) {
                Ok(members) => self.apt.open_members(&src.name, &members),
                Err(e) => self.apt.error = Some(e.to_string()),
            }
        }
        self.source = Some(Arc::new(src));
        self.changed();
        if let Tab::Panel(p) = self.tab
            && !self.panels().contains(&p)
        {
            self.tab = self.first_tab();
        }
        if self.tab == Tab::Apt && !self.has_apt() {
            self.tab = self.first_tab();
        }
        if self.tab == Tab::Level {
            self.tab = self.first_tab();
        }
    }

    /// Sets the second source.
    pub fn set_against(&mut self, src: Option<Source>) {
        self.against = src.map(Arc::new);
        self.changed();
    }

    fn changed(&mut self) {
        self.reports.clear();
        self.decoded = [None, None];
        self.level = 0;
        self.revision += 1;
    }

    /// A read is running.
    #[must_use]
    pub fn reading(&self) -> bool {
        !self.reading.is_empty()
    }

    /// Takes finished reads; whether anything changed.
    pub fn poll(&mut self) -> bool {
        let mut done = Vec::new();
        for (i, (slot, t)) in self.reading.iter().enumerate() {
            if let Some(r) = t.poll() {
                done.push((i, *slot, r));
            }
        }
        let any = !done.is_empty();
        for (i, slot, r) in done.into_iter().rev() {
            self.reading.remove(i);
            match r.map_err(|e| e.to_string()).and_then(|x| x) {
                Ok(src) => {
                    self.status = src.notes.join("; ");
                    match slot {
                        Slot::Asset => {
                            let open_panel = self.tab == Tab::Preview && self.follows.is_none();
                            self.set_source(src);
                            if open_panel {
                                self.tab = self.first_tab();
                            }
                        }
                        Slot::Against => self.set_against(Some(src)),
                    }
                }
                Err(e) => {
                    self.status = e;
                    if slot == Slot::Asset {
                        self.follows = None;
                    }
                }
            }
        }
        any
    }

    /// Waits for the reads (tests).
    pub fn wait(&mut self, limit: std::time::Duration) {
        let t = std::time::Instant::now();
        while self.reading() && t.elapsed() < limit {
            self.poll();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// The second source when compare mode is on.
    #[must_use]
    pub fn against(&self) -> Option<&Source> {
        if self.compare { self.against.as_deref() } else { None }
    }

    /// A panel's report for the asset open (worked out once per source).
    pub fn report(&mut self, p: PanelId) -> Option<&Report> {
        let src = self.source.clone()?;
        if !self.reports.iter().any(|(q, _)| *q == p) {
            let r = assetview::report(p, &src, self.against());
            self.reports.push((p, r));
        }
        self.reports.iter().find(|(q, _)| *q == p).map(|(_, r)| r)
    }

    /// Compare mode switched: the reports are worked out again.
    pub fn set_compare(&mut self, on: bool) {
        if self.compare != on {
            self.compare = on;
            self.changed();
        }
    }

    /// The texture of the asset open (0) or of the second source (1), decoded once.
    pub fn decoded(&mut self, which: usize) -> Option<Arc<Result<Decoded, String>>> {
        let src = match which {
            0 => self.source.clone()?,
            _ => self.against.clone().filter(|_| self.compare)?,
        };
        if src.kind != AssetKind::Texture {
            return None;
        }
        let slot = self.decoded.get_mut(which)?;
        if slot.is_none() {
            *slot = Some(Arc::new(assetview::texture::decode(&src)));
        }
        slot.clone()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests")]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_and_an_empty_box_say_so() {
        assert!(read(None, "").unwrap_err().contains("type an asset"));
        assert!(read(None, "C:\\nowhere\\x.res").unwrap_err().contains("no such file"));
        assert!(read(None, "objects/x").unwrap_err().contains("no game copy"));
    }

    #[test]
    fn a_file_opens_on_its_first_panel() {
        let dir = std::env::temp_dir().join(format!("bc2_editor_av_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("t.res");
        let pic = bc2_formats::itexture::Picture {
            w: 8,
            h: 8,
            rgb: vec![[10, 20, 30]; 64],
        };
        std::fs::write(
            &f,
            bc2_formats::itexture::encode(&pic, bc2_formats::itexture::Format::Dxt1, 0, true),
        )
        .unwrap();
        let mut v = Viewer::default();
        v.open(None, &f.to_string_lossy());
        v.wait(std::time::Duration::from_secs(10));
        assert_eq!(v.tab, Tab::Panel(PanelId::Textures), "{}", v.status);
        assert!(v.report(PanelId::Textures).unwrap().ok());
        assert!(v.decoded(0).unwrap().is_ok());
        assert!(v.decoded(1).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A BIGF archive of the synthetic movie (AV-P17's fixture), as a `.res` file's bytes.
    fn movie_bytes() -> Vec<u8> {
        let members = bc2_menu::aptview::fixture::movie(true, false);
        let mut index = Vec::new();
        let mut data: Vec<u8> = Vec::new();
        let head: usize = 16 + members.items.iter().map(|(n, _)| 8 + n.len() + 1).sum::<usize>();
        let base = head.next_multiple_of(16);
        for (name, bytes) in &members.items {
            index.extend(u32::try_from(base + data.len()).unwrap().to_be_bytes());
            index.extend(u32::try_from(bytes.len()).unwrap().to_be_bytes());
            index.extend(name.as_bytes());
            index.push(0);
            data.extend(bytes.iter().copied());
        }
        let mut b = b"BIGF".to_vec();
        b.extend(0u32.to_be_bytes());
        b.extend(u32::try_from(members.len()).unwrap().to_be_bytes());
        b.extend(0u32.to_be_bytes());
        b.extend(index);
        b.resize(base, 0);
        b.extend(data);
        b
    }

    #[test]
    fn a_menu_movie_opens_on_the_apt_panel() {
        let mut v = Viewer::default();
        v.set_source(Source::from_bytes("menu.res", Origin::GameCopy, movie_bytes()));
        assert!(v.has_apt());
        assert_eq!(v.first_tab(), Tab::Apt);
        assert!(v.apt.error.is_none(), "{:?}", v.apt.error);
        assert_eq!(v.apt.json().pointer("/display_list/frame"), Some(&serde_json::json!(0)));
        // a texture has no APT tab
        v.tab = Tab::Apt;
        let pic = bc2_formats::itexture::Picture {
            w: 8,
            h: 8,
            rgb: vec![[1, 2, 3]; 64],
        };
        let tex = bc2_formats::itexture::encode(&pic, bc2_formats::itexture::Format::Dxt1, 0, true);
        v.set_source(Source::from_bytes("t.res", Origin::GameCopy, tex));
        assert!(!v.has_apt());
        assert_eq!(v.tab, Tab::Panel(PanelId::Textures));
    }

    #[test]
    fn a_level_folder_opens_on_the_level_inspector() {
        let dir = std::env::temp_dir()
            .join(format!("av_p18_lv_{}", std::process::id()))
            .join("mp_009cq");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("level-00.fbrb"), b"x").unwrap();
        let game = dir.parent().unwrap().to_path_buf();
        let mut v = Viewer::default();
        assert!(
            !v.open_level(Some(&game), "Objects/Props/Crate/Crate_Mesh"),
            "an asset name is not a level"
        );
        assert!(
            !v.open_level(None, &dir.to_string_lossy()),
            "no game copy: no level view"
        );
        assert!(v.open_level(Some(&game), &dir.to_string_lossy()));
        assert_eq!(v.tab, Tab::Level);
        assert_eq!(v.level_check.as_ref().map(|l| l.level.as_str()), Some("mp_009cq"));
        // an asset opened afterwards leaves the level tab
        v.set_source(Source::from_bytes("menu.res", Origin::GameCopy, movie_bytes()));
        assert_eq!(v.tab, Tab::Apt);
        let _ = std::fs::remove_dir_all(game);
    }
}
