//! Dragging files within Aptus, and to and from other programs.

use aptus_core::location::Location;
use aptus_core::operation::{drop_effect, Effect};
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};
use windows::core::{implement, Ref, Result, BOOL, HRESULT};
use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC, E_INVALIDARG,
    E_NOTIMPL, HWND, OLE_E_ADVISENOTSUPPORTED, POINT, POINTL, S_OK,
};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{
    CoCreateInstance, IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA,
    CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl, RegisterDragDrop,
    ReleaseStgMedium, RevokeDragDrop, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE,
    DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::{
    MK_CONTROL, MK_LBUTTON, MK_SHIFT, MODIFIERKEYS_FLAGS,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    CLSID_DragDropHelper, IDropTargetHelper, ILFindLastID, ILFree, IShellFolder, SHBindToParent,
    SHCreateDataObject, SHDoDragDrop, SHParseDisplayName, HDROP,
};

use crate::app::{App, APP};
use crate::clipboard;
use crate::win::{pointer, wide};

/// Somewhere that files can be dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    /// A tab, by its position.
    Tab(usize),
    /// A folder in a tree, with the side it is on.
    Tree(usize, Location),
    /// A folder in a list, by its row, or the empty space of the list.
    List(usize, Option<usize>),
}

/// The drag in progress over the window, if any.
#[derive(Default)]
pub struct Dragging {
    items: RefCell<Vec<Location>>,
    /// Items being dragged from a phone.  Other programs cannot accept them.
    from_phone: RefCell<Vec<Location>>,
    /// Where the pointer is, and since when.
    pub spot: RefCell<Option<Spot>>,
    since: Cell<Option<Instant>>,
    scrolled: Cell<Option<Instant>>,
}

/// A list of items in the form used by the shell, freed when dropped.
struct ItemId(*mut ITEMIDLIST);

impl ItemId {
    fn of(path: &str) -> Option<ItemId> {
        let path = wide(path);
        let mut id = std::ptr::null_mut();
        // SAFETY: the text and the result are live.
        unsafe { SHParseDisplayName(pointer(&path), None, &mut id, 0, None) }.ok()?;
        (!id.is_null()).then_some(ItemId(id))
    }
}

impl Drop for ItemId {
    fn drop(&mut self) {
        // SAFETY: it was allocated by the shell and is freed only here.
        unsafe { ILFree(Some(self.0)) };
    }
}

/// Starts accepting files dropped on the window.
pub fn accept_drops(window: HWND) {
    // SAFETY: creating the helper has no requirements beyond COM being ready.
    let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) };
    let target: IDropTarget = Target { helper: helper.ok() }.into();
    // SAFETY: OLE is ready, and Windows keeps its own reference to the target.
    if let Err(error) = unsafe { RegisterDragDrop(window, &target) } {
        crate::log::write(&format!("Dropping files is not available: {error}"));
    }
}

pub fn stop_accepting_drops(window: HWND) {
    // SAFETY: the window is ours.
    let _ = unsafe { RevokeDragDrop(window) };
}

/// The files in something being dragged.
fn files_in(data: &IDataObject) -> Vec<Location> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // SAFETY: the format matches how the result is read, and it is released
    // exactly once.
    unsafe {
        let Ok(mut medium) = data.GetData(&format) else {
            return Vec::new();
        };
        let paths = clipboard::paths_in(HDROP(medium.u.hGlobal.0));
        ReleaseStgMedium(&mut medium);
        paths.into_iter().map(Location::Path).collect()
    }
}

/// Something to drag that other programs can make no use of.  Windows can
/// supply this itself, but Wine cannot.
#[implement(IDataObject)]
struct NoData;

// The methods take these arguments because Windows defines them that way.
#[allow(non_snake_case)]
impl IDataObject_Impl for NoData_Impl {
    fn GetData(&self, _format: *const FORMATETC) -> Result<STGMEDIUM> {
        Err(DV_E_FORMATETC.into())
    }

    fn GetDataHere(&self, _format: *const FORMATETC, _medium: *mut STGMEDIUM) -> Result<()> {
        Err(DV_E_FORMATETC.into())
    }

    fn QueryGetData(&self, _format: *const FORMATETC) -> HRESULT {
        DV_E_FORMATETC
    }

    fn GetCanonicalFormatEtc(&self, _from: *const FORMATETC, _to: *mut FORMATETC) -> HRESULT {
        E_NOTIMPL
    }

    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn EnumFormatEtc(&self, _direction: u32) -> Result<IEnumFORMATETC> {
        Err(E_NOTIMPL.into())
    }

    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _connection: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

/// Decides when a drag ends, where Windows does not do so itself.
#[implement(IDropSource)]
struct Source;

#[allow(non_snake_case)]
impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if (keys.0 & MK_LBUTTON.0) == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Receives files dragged over the window.
#[implement(IDropTarget)]
struct Target {
    /// Draws the picture of what is being dragged.
    helper: Option<IDropTargetHelper>,
}

fn point(position: &POINTL) -> POINT {
    POINT { x: position.x, y: position.y }
}

/// Converts what we would do to what the other program allows.
fn answer(effect: Option<Effect>, allowed: DROPEFFECT) -> DROPEFFECT {
    let wanted = match effect {
        Some(Effect::Copy) => DROPEFFECT_COPY,
        Some(Effect::Move) => DROPEFFECT_MOVE,
        None => return DROPEFFECT_NONE,
    };
    if (allowed.0 & wanted.0) != 0 {
        wanted
    } else if (allowed.0 & DROPEFFECT_COPY.0) != 0 {
        DROPEFFECT_COPY
    } else {
        DROPEFFECT_NONE
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        position: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let (Some(app), Some(data)) = (APP.get(), data.as_ref()) else {
            return Ok(());
        };
        app.dragging.items.replace(app.dragged_items(data));
        // SAFETY: `effect` is supplied by Windows for the length of the call.
        unsafe {
            *effect = answer(app.dragged_over(point(position), keys), *effect);
            if let Some(helper) = &self.helper {
                let _ = helper.DragEnter(app.window.get(), data, &point(position), *effect);
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        position: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        if let Some(app) = APP.get() {
            // SAFETY: as above.
            unsafe {
                *effect = answer(app.dragged_over(point(position), keys), *effect);
                if let Some(helper) = &self.helper {
                    let _ = helper.DragOver(&point(position), *effect);
                }
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(app) = APP.get() {
            app.drag_ended();
        }
        if let Some(helper) = &self.helper {
            // SAFETY: the call has no memory safety requirements.
            let _ = unsafe { helper.DragLeave() };
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        position: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let (Some(app), Some(data)) = (APP.get(), data.as_ref()) else {
            return Ok(());
        };
        let items = app.dragged_items(data);
        // SAFETY: as above.
        unsafe {
            let chosen = answer(app.dragged_over(point(position), keys), *effect);
            *effect = chosen;
            if let Some(helper) = &self.helper {
                let _ = helper.Drop(data, &point(position), chosen);
            }
            let folder = app.spot_at(point(position)).and_then(|spot| app.folder_at(&spot));
            app.drag_ended();
            if let Some(folder) = folder.filter(|_| chosen != DROPEFFECT_NONE) {
                let how = if chosen == DROPEFFECT_MOVE { Effect::Move } else { Effect::Copy };
                app.transfer(&items, &folder, how, false);
            }
            // Aptus moves the files itself.  Reporting a move could make the
            // other program delete the originals, perhaps before they have
            // been copied.
            if chosen == DROPEFFECT_MOVE {
                *effect = DROPEFFECT_NONE;
            }
        }
        Ok(())
    }
}

impl App {
    /// Drags files until they are dropped somewhere.  They must all be in the
    /// same folder.
    pub fn start_drag(&self, items: &[Location]) {
        if items.iter().any(Location::is_on_phone) {
            self.dragging.from_phone.replace(items.to_vec());
            // SAFETY: the arguments are optional.  The object is empty, as
            // the items have no form that other programs could use.
            let data = unsafe {
                SHCreateDataObject::<Option<&IDataObject>, IDataObject>(None, None, None)
            };
            let data = data.unwrap_or_else(|_| NoData.into());
            if let Err(error) = self.drag_data(&data) {
                crate::log::write(&format!("Dragging failed: {error}"));
            }
            self.dragging.from_phone.take();
            self.drag_ended();
            return;
        }
        let ids: Vec<ItemId> =
            items.iter().filter_map(Location::as_path).filter_map(ItemId::of).collect();
        let Some(first) = ids.first() else {
            return;
        };
        // SAFETY: the identifiers stay alive until the drag has ended.
        let result = unsafe {
            let names: Vec<*const ITEMIDLIST> =
                ids.iter().map(|id| ILFindLastID(id.0) as *const _).collect();
            SHBindToParent::<IShellFolder>(first.0, None)
                .and_then(|folder| {
                    folder.GetUIObjectOf::<IDataObject>(self.window.get(), &names, None)
                })
                .and_then(|data| self.drag_data(&data))
        };
        if let Err(error) = result {
            crate::log::write(&format!("Dragging failed: {error}"));
        }
        self.drag_ended();
    }

    /// The items being dragged over the window.
    fn dragged_items(&self, data: &IDataObject) -> Vec<Location> {
        let from_phone = self.dragging.from_phone.borrow().clone();
        if from_phone.is_empty() {
            files_in(data)
        } else {
            from_phone
        }
    }

    fn drag_data(&self, data: &IDataObject) -> Result<()> {
        // Whoever receives the files does the copying or moving.
        let allowed = DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0);
        // SAFETY: the data and source are live throughout both calls.
        unsafe {
            // This draws a picture of the files beside the pointer.
            match SHDoDragDrop(Some(self.window.get()), data, None, allowed) {
                Err(error) if error.code() == E_INVALIDARG => {
                    // Wine cannot provide its own source, unlike Windows.
                    let source: IDropSource = Source.into();
                    let mut effect = DROPEFFECT_NONE;
                    DoDragDrop(data, &source, allowed, &mut effect).ok()
                }
                result => result.map(|_| ()),
            }
        }
    }

    /// What is under the pointer.
    fn spot_at(&self, position: POINT) -> Option<Spot> {
        let mut inside = position;
        // SAFETY: the window is ours and the point is live.
        let _ = unsafe { ScreenToClient(self.window.get(), &mut inside) };
        if let Some(tab) = self.tab_at(inside) {
            return Some(Spot::Tab(tab));
        }
        let sides = self.session.borrow().tab().panes.len();
        (0..sides).find_map(|side| {
            if let Some(location) = self.tree_folder_at(side, position) {
                return Some(Spot::Tree(side, location));
            }
            self.list_row_at(side, position).map(|row| Spot::List(side, row))
        })
    }

    /// The folder that a drop would go into.
    fn folder_at(&self, spot: &Spot) -> Option<Location> {
        match spot {
            Spot::Tab(index) => {
                let session = self.session.borrow();
                session.tabs().get(*index).map(|tab| tab.pane().location.clone())
            }
            Spot::Tree(_, location) => Some(location.clone()),
            Spot::List(side, Some(row)) => self.folder_on_row(*side, *row),
            Spot::List(side, None) => self.location_of(*side),
        }
    }

    /// Follows a drag, and says what dropping here would do.
    fn dragged_over(&self, position: POINT, keys: MODIFIERKEYS_FLAGS) -> Option<Effect> {
        const HOVER_TIME: Duration = Duration::from_millis(700);
        const SCROLL_INTERVAL: Duration = Duration::from_millis(60);
        let spot = self.spot_at(position);
        let now = Instant::now();
        if *self.dragging.spot.borrow() != spot {
            self.dragging.spot.replace(spot.clone());
            self.dragging.since.set(Some(now));
            self.repaint_lists();
            self.repaint_chrome();
        } else if self.dragging.since.get().is_some_and(|since| (now - since) > HOVER_TIME) {
            // Waiting over a tab or a closed folder opens it, but only once.
            self.dragging.since.set(None);
            match &spot {
                Some(Spot::Tab(index)) => self.change(|session| session.activate(*index)),
                Some(Spot::Tree(side, location)) => self.set_expanded(*side, location, true),
                _ => {}
            }
        }
        let is_time =
            self.dragging.scrolled.get().is_none_or(|last| (now - last) > SCROLL_INTERVAL);
        if is_time {
            self.dragging.scrolled.set(Some(now));
            self.scroll_for_drag(position);
        }
        let folder = self.folder_at(&spot?)?;
        let is_down = |key: MODIFIERKEYS_FLAGS| (keys.0 & key.0) != 0;
        let items = self.dragging.items.borrow();
        drop_effect(&items, &folder, is_down(MK_CONTROL), is_down(MK_SHIFT), &Location::root)
    }

    fn drag_ended(&self) {
        self.dragging.items.borrow_mut().clear();
        if self.dragging.spot.take().is_some() {
            self.repaint_lists();
            self.repaint_chrome();
        }
    }
}
