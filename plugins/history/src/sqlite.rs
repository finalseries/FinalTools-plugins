//! SQLite as Windows has it (`winsqlite3.dll`, part of Windows 10 and later): as much of it as reading a history takes.
//! <https://learn.microsoft.com/windows/win32/devnotes/winsqlite3> and <https://sqlite.org/c3ref/intro.html>.

use std::ffi::{c_char, c_int, c_void, CString};
use std::ptr::{null, null_mut};

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "C" {
    fn sqlite3_open_v2(
        file: *const c_char,
        db: *mut *mut c_void,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_close_v2(db: *mut c_void) -> c_int;
    fn sqlite3_prepare_v2(
        db: *mut c_void,
        sql: *const c_char,
        length: c_int,
        statement: *mut *mut c_void,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_step(statement: *mut c_void) -> c_int;
    fn sqlite3_finalize(statement: *mut c_void) -> c_int;
    fn sqlite3_column_text(statement: *mut c_void, column: c_int) -> *const u8;
    fn sqlite3_column_blob(statement: *mut c_void, column: c_int) -> *const u8;
    fn sqlite3_column_bytes(statement: *mut c_void, column: c_int) -> c_int;
    fn sqlite3_column_int64(statement: *mut c_void, column: c_int) -> i64;
}

const OK: c_int = 0;
const ROW: c_int = 100;
const DONE: c_int = 101;
const OPEN_READONLY: c_int = 0x1;
const OPEN_READWRITE: c_int = 0x2;
const OPEN_URI: c_int = 0x40;

/// SQLite's number for what went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failed(pub i32);

pub struct Database(*mut c_void);

impl Database {
    /// By its `file:` address or its path, to read or, where a log is still to be worked in, to write too.
    pub fn open(uri: &str, write: bool) -> Result<Database, Failed> {
        let uri = CString::new(uri).map_err(|_| Failed(-1))?;
        let way = if write { OPEN_READWRITE } else { OPEN_READONLY };
        let mut db = null_mut();
        // SAFETY: the text lives through the call. What it gives, also when it fails, is closed once, by the drop.
        let result = unsafe { sqlite3_open_v2(uri.as_ptr(), &mut db, way | OPEN_URI, null()) };
        let db = Database(db);
        if result == OK {
            Ok(db)
        } else {
            Err(Failed(result))
        }
    }

    /// Each row of what `sql` asks for.
    pub fn each(&self, sql: &str, mut row: impl FnMut(&Row)) -> Result<(), Failed> {
        self.try_each(sql, |found| {
            row(found);
            Ok(())
        })
    }

    /// Stops at the first error from SQLite or the reader.
    pub(crate) fn try_each(
        &self,
        sql: &str,
        mut row: impl FnMut(&Row) -> Result<(), Failed>,
    ) -> Result<(), Failed> {
        let sql = CString::new(sql).map_err(|_| Failed(-1))?;
        let mut statement = null_mut();
        // SAFETY: the database is open, and the text lives through the call.
        let result =
            unsafe { sqlite3_prepare_v2(self.0, sql.as_ptr(), -1, &mut statement, null_mut()) };
        let found = Row(statement);
        if result != OK {
            return Err(Failed(result));
        }
        loop {
            // SAFETY: the statement was made above and lives until `found` goes.
            match unsafe { sqlite3_step(found.0) } {
                ROW => row(&found)?,
                DONE => return Ok(()),
                other => return Err(Failed(other)),
            }
        }
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        // SAFETY: from `open`, closed here alone. A null one is nothing to it.
        unsafe { sqlite3_close_v2(self.0) };
    }
}

/// The row a statement is at.
pub struct Row(*mut c_void);

impl Row {
    /// Empty for what is no text.
    pub fn text(&self, column: i32) -> String {
        // SAFETY: the statement is at a row. The text is valid until the next call for this column, and is copied before
        // it; its length is asked for after it, as SQLite wants it.
        unsafe {
            let text = sqlite3_column_text(self.0, column);
            if text.is_null() {
                return String::new();
            }
            let length = sqlite3_column_bytes(self.0, column).max(0) as usize;
            String::from_utf8_lossy(std::slice::from_raw_parts(text, length)).into_owned()
        }
    }

    /// Empty for what has no bytes.
    pub fn bytes(&self, column: i32) -> Vec<u8> {
        // SAFETY: as for `text`.
        unsafe {
            let bytes = sqlite3_column_blob(self.0, column);
            if bytes.is_null() {
                return Vec::new();
            }
            let length = sqlite3_column_bytes(self.0, column).max(0) as usize;
            std::slice::from_raw_parts(bytes, length).to_vec()
        }
    }

    pub fn number(&self, column: i32) -> i64 {
        // SAFETY: the statement is at a row.
        unsafe { sqlite3_column_int64(self.0, column) }
    }
}

impl Drop for Row {
    fn drop(&mut self) {
        // SAFETY: from `try_each`, finished here alone. A null one is nothing to it.
        unsafe { sqlite3_finalize(self.0) };
    }
}
