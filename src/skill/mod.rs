//! Skill system — tools that agents can invoke.
//!
//! Skill trait, base classes, registry, service container.
//! Builtin skills: file ops, execution, search.

pub mod base;
pub mod builtin;
pub mod registry;
pub mod services;

pub use base::{Skill, SkillFactory};
pub use registry::SkillRegistry;
pub use services::{DefaultServiceContainer, ServiceContainer};
