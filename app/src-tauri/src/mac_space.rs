//! Keeps the window still while the user swipes between desktops.
//!
//! macOS slides a desktop's windows along with it, and redraws a window that is
//! on every desktop, which shows as a blink. So the window gets a space of its
//! own above the desktops, and leaves theirs. Both steps are needed. Apple has
//! no public way to do this: the functions are looked up when the app runs, and
//! without them the window works as before, but blinks.

use std::cell::OnceCell;
use std::ffi::{c_int, c_void, CStr};
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::{NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification};
use objc2_foundation::{NSArray, NSNotification, NSNumber};

const SKYLIGHT: &CStr = c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight";
/// Above every desktop and full-screen app.
const LEVEL: c_int = c_int::MAX;
/// Every kind of space a window can be on.
const ALL_SPACES: c_int = 7;

type Connection = c_int;
type SpaceId = u64;
type Ids = NSArray<NSNumber>;

struct SkyLight {
    connection: Connection,
    copy_spaces: unsafe extern "C" fn(Connection, c_int, &Ids) -> *mut Ids,
    add: unsafe extern "C" fn(Connection, &Ids, &Ids),
    remove: unsafe extern "C" fn(Connection, &Ids, &Ids),
}

struct OwnSpace {
    skylight: SkyLight,
    space: SpaceId,
}

thread_local! {
    /// Only used on the main thread. `None` when macOS lacks the functions.
    static OWN_SPACE: OnceCell<Option<OwnSpace>> = const { OnceCell::new() };
}

/// Moves the window with this number into Lytra's own space, or puts it back
/// there. Call on the main thread, once the window is on screen.
pub fn keep(window_number: isize) {
    OWN_SPACE.with(|own| {
        if let Some(own) = own.get_or_init(OwnSpace::create) {
            own.keep(window_number);
        }
    });
}

/// Calls `keep` after every switch, because macOS can put the window back on
/// the desktops then. Lasts as long as the app.
pub fn keep_after_switches(window_number: isize) {
    let block = RcBlock::new(move |_: NonNull<NSNotification>| keep(window_number));
    // SAFETY: with no queue the block runs where the notification is posted,
    // which AppKit does on the main thread. It captures only a number.
    let observer = unsafe {
        NSWorkspace::sharedWorkspace()
            .notificationCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceActiveSpaceDidChangeNotification),
                None,
                None,
                &block,
            )
    };
    std::mem::forget(observer);
}

impl OwnSpace {
    fn create() -> Option<Self> {
        let level = match std::env::var("LYTRA_SPACE_LEVEL") {
            Ok(value) => value.parse().ok()?,
            Err(_) => LEVEL,
        };
        // SAFETY: these signatures are the ones other Mac apps use for the same
        // functions, which have not changed since macOS 10.
        let own = unsafe {
            let library = libc::dlopen(SKYLIGHT.as_ptr(), libc::RTLD_LAZY);
            if library.is_null() {
                None
            } else {
                Self::load(library, level)
            }
        };
        if own.is_none() {
            eprintln!("lytra: the window may blink when switching desktops");
        }
        own
    }

    unsafe fn load(library: *mut c_void, level: c_int) -> Option<Self> {
        macro_rules! function {
            ($name:literal as $type:ty) => {{
                let address = libc::dlsym(library, $name.as_ptr());
                if address.is_null() {
                    return None;
                }
                std::mem::transmute::<*mut c_void, $type>(address)
            }};
        }
        let connect = function!(c"CGSMainConnectionID" as unsafe extern "C" fn() -> Connection);
        let create = function!(
            c"CGSSpaceCreate" as unsafe extern "C" fn(Connection, c_int, *const c_void) -> SpaceId
        );
        let set_level = function!(
            c"CGSSpaceSetAbsoluteLevel" as unsafe extern "C" fn(Connection, SpaceId, c_int)
        );
        let show = function!(c"CGSShowSpaces" as unsafe extern "C" fn(Connection, &Ids));
        let skylight = SkyLight {
            copy_spaces: function!(
                c"CGSCopySpacesForWindows"
                    as unsafe extern "C" fn(Connection, c_int, &Ids) -> *mut Ids
            ),
            add: function!(
                c"CGSAddWindowsToSpaces" as unsafe extern "C" fn(Connection, &Ids, &Ids)
            ),
            remove: function!(
                c"CGSRemoveWindowsFromSpaces" as unsafe extern "C" fn(Connection, &Ids, &Ids)
            ),
            connection: connect(),
        };
        // 1 makes a plain space, not one shown as a desktop in Mission Control.
        let space = create(skylight.connection, 1, std::ptr::null());
        if space == 0 {
            return None;
        }
        set_level(skylight.connection, space, level);
        show(skylight.connection, &ids(&[space]));
        // The window server removes the space when the app ends.
        Some(Self { skylight, space })
    }

    fn keep(&self, window_number: isize) {
        let SkyLight {
            connection,
            copy_spaces,
            add,
            remove,
        } = self.skylight;
        let window = NSArray::from_retained_slice(&[NSNumber::new_isize(window_number)]);
        // SAFETY: checked when loaded; the copied array is ours to release.
        unsafe {
            add(connection, &window, &ids(&[self.space]));
            let Some(on) = Retained::from_raw(copy_spaces(connection, ALL_SPACES, &window)) else {
                return;
            };
            let desktops: Vec<SpaceId> = on
                .iter()
                .map(|space| space.as_u64())
                .filter(|space| *space != self.space)
                .collect();
            if std::env::var_os("LYTRA_SPACE_LOG").is_some() {
                eprintln!(
                    "spaces: own {}, on {:?}, left {desktops:?}, now {:?}",
                    self.space,
                    on.iter().map(|s| s.as_u64()).collect::<Vec<_>>(),
                    std::time::SystemTime::now()
                );
            }
            if !desktops.is_empty() {
                remove(connection, &window, &ids(&desktops));
                if std::env::var_os("LYTRA_SPACE_LOG").is_some() {
                    if let Some(on) =
                        Retained::from_raw(copy_spaces(connection, ALL_SPACES, &window))
                    {
                        eprintln!(
                            "spaces: after {:?}",
                            on.iter().map(|s| s.as_u64()).collect::<Vec<_>>()
                        );
                    }
                }
            }
        }
    }
}

fn ids(spaces: &[SpaceId]) -> Retained<Ids> {
    let numbers: Vec<_> = spaces.iter().map(|id| NSNumber::new_u64(*id)).collect();
    NSArray::from_retained_slice(&numbers)
}
