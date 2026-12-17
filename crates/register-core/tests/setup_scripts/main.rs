//! The setup scripts under `setup/`, each run against stand-ins for the command-line tools it
//! calls. What the providers themselves do with these commands is not checked.
#![cfg(unix)]

mod amazon;
mod google;
mod releases;
mod run;
mod stand_in;
