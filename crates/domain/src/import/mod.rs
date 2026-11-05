//! Importing NC programs into setups, whatever file format they come in: planning it (`plan`),
//! with what it asks about each program, and applying it as answered (`apply`); what new setups
//! start from (`context`), which setup a program goes to (`setups`), what is said of files that
//! cannot be used and what moves between setups (`files`), and what reads the programs (`reader`),
//! which the file formats implement.

pub mod apply;
pub mod context;
pub mod files;
pub mod plan;
pub mod reader;
pub mod setups;
