//! CAXA Electronic Board and PLM/PDM delivery adapter contracts for AAD v0.2
//! (WBS R4, lane `caxa-plm-adapter`).
//!
//! This crate provides deterministic, offline-testable script and payload
//! generators plus strict validators. It does **not** claim that CAXA Electronic
//! Board, ObjectCRX, or a PLM server is connected; every cross-system boundary
//! is represented as data or as a generated text artifact.

mod caxa;
mod contract;
mod error;
mod plm;
mod receipt;
mod validate;

pub use caxa::{
    escape_vbs_string, CaxaBridge, CaxaImportPlan, CaxaImportStep, CaxaStepBoundary, CaxaVbsAdapter,
};
pub use contract::adapter_contract_markdown;
pub use error::AdapterError;
pub use plm::{validate_payload, PdmProperties, PlmBomRow, PlmPayload, PlmPropertyMapper};
pub use receipt::{parse_receipt, validate_receipt, PlmReceipt};

#[cfg(test)]
mod tests;
