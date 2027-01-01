//! The differences between operating systems that matter to the core.
//!
//! These are values rather than conditional compilation, so that the tests can
//! check the rules of every system on any of them.

/// An operating system that Aptus runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Windows,
    Linux,
}

impl System {
    /// The one that this program was built for.  Only the front ends should
    /// need it: everything else is told which system to follow.
    pub const fn this() -> System {
        if cfg!(windows) {
            System::Windows
        } else {
            System::Linux
        }
    }

    /// What goes between the names in a path.
    pub fn separator(self) -> char {
        match self {
            System::Windows => '\\',
            System::Linux => '/',
        }
    }

    /// Whether a letter separates the names in a path typed by the user.
    /// Windows accepts both kinds, but on Linux a name may contain `\`.
    pub fn is_separator(self, letter: char) -> bool {
        (letter == '/') || ((letter == '\\') && (self == System::Windows))
    }
}
