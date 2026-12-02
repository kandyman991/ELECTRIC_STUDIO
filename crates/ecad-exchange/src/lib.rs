//! Exchange with the outside: the PLC programming side and manufacturers' product data.
//!
//! [`products`], [`csv`], [`package`], [`worker`], [`zipsafe`]: product lists from CSV and
//! Excel and portable library packages, read defensively into neutral candidates (M9).
//!
//! [`tia`]: the TIA Portal PLC tag table. The schematic's PLC channels go out as tags (name,
//! data type, address, comment) that TIA Portal imports; symbols and comments renamed in TIA
//! Portal come back by address.
//!
//! [`archive`]: project archives (S1), admitted through [`zipsafe`] and checked against their
//! manifest.

pub mod archive;
pub mod csv;
mod manufacturer;
pub mod package;
pub mod products;
pub mod tia;
pub mod worker;
pub mod zipsafe;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExchangeError {
    #[error("can't write the tag table: {0}")]
    Write(String),
    #[error("can't read the tag table: {0}")]
    Read(String),
    #[error("the tag table has no `{0}` column")]
    MissingColumn(&'static str),
    #[error("two channels share an address: {}", .0.join("; "))]
    SharedAddresses(Vec<String>),
    #[error(transparent)]
    Model(#[from] ecad_model::ModelError),
}

pub type Result<T> = std::result::Result<T, ExchangeError>;
