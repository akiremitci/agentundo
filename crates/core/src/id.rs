// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: id.rs
// Author: Ahmet Kiremitci
// Description: Strongly typed entity identifiers used across module contracts

use std::fmt;
use std::str::FromStr;

use crate::error::{CoreError, CoreResult};

/// Defines a positive, strongly typed identifier newtype.
macro_rules! define_id_type {
    ($(#[$attr:meta])* $name:ident, $entity:literal) => {
        $(#[$attr])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(i64);

        impl $name {
            /// Creates an identifier, rejecting zero and negative values.
            pub fn new(value: i64) -> CoreResult<Self> {
                if value <= 0 {
                    return Err(CoreError::invalid_input(format!(
                        concat!($entity, " id must be positive, got {}"),
                        value
                    )));
                }
                Ok(Self(value))
            }

            /// Returns the numeric value of the identifier.
            pub fn get(self) -> i64 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }

        impl FromStr for $name {
            type Err = CoreError;

            fn from_str(value: &str) -> CoreResult<Self> {
                let parsed = value.trim().parse::<i64>().map_err(|_| {
                    CoreError::invalid_input(format!(
                        concat!("invalid ", $entity, " id: {}"),
                        value
                    ))
                })?;
                Self::new(parsed)
            }
        }
    };
}

define_id_type!(
    /// Identifies a registered project.
    ProjectId,
    "project"
);
define_id_type!(
    /// Identifies a tracking session inside a project.
    SessionId,
    "session"
);
define_id_type!(
    /// Identifies a single tracked operation inside a session.
    OperationId,
    "operation"
);
define_id_type!(
    /// Identifies a persisted change set.
    ChangeSetId,
    "change set"
);
define_id_type!(
    /// Identifies a registered development tool.
    ToolId,
    "tool"
);
define_id_type!(
    /// Identifies one instance of a development tool inside a project.
    ToolInstanceId,
    "tool instance"
);
define_id_type!(
    /// Identifies a real agent identity, scoped to a project and tool.
    AgentId,
    "agent"
);
define_id_type!(
    /// Identifies one uninterrupted execution segment of a session.
    ExecutionSegmentId,
    "execution segment"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_ids_round_trip_through_text() {
        let id = ProjectId::new(42).expect("valid id");
        assert_eq!(id.get(), 42);
        assert_eq!(id.to_string(), "42");
        assert_eq!("42".parse::<ProjectId>().expect("parses"), id);
    }

    #[test]
    fn non_positive_ids_are_rejected() {
        assert!(matches!(
            ProjectId::new(0),
            Err(CoreError::InvalidInput { .. })
        ));
        assert!(matches!(
            SessionId::new(-1),
            Err(CoreError::InvalidInput { .. })
        ));
    }

    #[test]
    fn malformed_text_is_rejected() {
        assert!("abc".parse::<OperationId>().is_err());
        assert!("0".parse::<ChangeSetId>().is_err());
    }

    #[test]
    fn identifiers_are_ordered_by_value() {
        let mut ids = vec![
            ProjectId::new(3).unwrap(),
            ProjectId::new(1).unwrap(),
            ProjectId::new(2).unwrap(),
        ];
        ids.sort();
        assert_eq!(
            ids,
            vec![
                ProjectId::new(1).unwrap(),
                ProjectId::new(2).unwrap(),
                ProjectId::new(3).unwrap()
            ]
        );
    }
}
