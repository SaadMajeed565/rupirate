//! Supervisor pools: which workers should run, as commands.

use crate::error::PulseError;

/// One worker pool: a connection, its queues in priority order, and
/// how many worker processes should run them.
///
/// The framework has no supervisor process or worker registry to
/// configure: workers are `queue:work` processes your process
/// manager runs. A pool therefore renders the exact commands to
/// run, one per process, and validates the shape. Pulse does not
/// start, stop, or balance processes it cannot see; claiming
/// otherwise would be a dashboard fiction.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SupervisorPool {
    /// Pool name, for your process manager.
    pub name: String,
    /// Queue connection to work.
    pub connection: String,
    /// Queues in priority order.
    pub queues: Vec<String>,
    /// Worker processes in the pool.
    pub processes: u32,
    /// Jobs each process runs at the same time.
    pub concurrency: u16,
}

impl SupervisorPool {
    /// A pool with one process and one job at a time.
    #[must_use]
    pub fn new(name: impl Into<String>, connection: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            connection: connection.into(),
            queues: vec!["default".to_owned()],
            processes: 1,
            concurrency: 1,
        }
    }

    /// Set the queues, in priority order.
    #[must_use]
    pub fn queues(mut self, queues: &[&str]) -> Self {
        self.queues = queues.iter().map(|q| (*q).to_owned()).collect();
        self
    }

    /// Set the process count.
    #[must_use]
    pub fn processes(mut self, processes: u32) -> Self {
        self.processes = processes;
        self
    }

    /// Set how many jobs each process runs at the same time.
    #[must_use]
    pub fn concurrency(mut self, concurrency: u16) -> Self {
        self.concurrency = concurrency;
        self
    }

    /// Check the pool shape.
    ///
    /// # Errors
    ///
    /// [`PulseError::InvalidInput`] naming the broken rule. Names
    /// are restricted to plain identifiers so a rendered command
    /// never needs shell quoting and cannot smuggle flags.
    pub fn validate(&self) -> Result<(), PulseError> {
        let plain = |value: &str| {
            !value.is_empty()
                && value.len() <= 64
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        };
        if !plain(&self.name) {
            return Err(PulseError::InvalidInput(
                "the pool name must be a plain identifier".to_owned(),
            ));
        }
        if !plain(&self.connection) {
            return Err(PulseError::InvalidInput(
                "the pool connection must be a plain identifier".to_owned(),
            ));
        }
        if self.queues.is_empty() || self.queues.len() > 32 || !self.queues.iter().all(|q| plain(q))
        {
            return Err(PulseError::InvalidInput(
                "the pool queues must be 1 to 32 plain identifiers".to_owned(),
            ));
        }
        if self.processes == 0 || self.processes > 256 {
            return Err(PulseError::InvalidInput(
                "the pool processes must be between 1 and 256".to_owned(),
            ));
        }
        if self.concurrency == 0 || self.concurrency > 256 {
            return Err(PulseError::InvalidInput(
                "the pool concurrency must be between 1 and 256".to_owned(),
            ));
        }
        Ok(())
    }

    /// The `queue:work` command for one process in this pool.
    ///
    /// # Errors
    ///
    /// [`PulseError::InvalidInput`] when the pool is invalid.
    pub fn command(&self) -> Result<String, PulseError> {
        self.validate()?;
        Ok(format!(
            "queue:work {} --queue={} --concurrency={}",
            self.connection,
            self.queues.join(","),
            self.concurrency
        ))
    }

    /// One command per process, identical by design: the framework
    /// worker claims jobs safely across processes, so a pool is the
    /// same command run `processes` times under your process
    /// manager.
    ///
    /// # Errors
    ///
    /// [`PulseError::InvalidInput`] when the pool is invalid.
    pub fn commands(&self) -> Result<Vec<String>, PulseError> {
        let command = self.command()?;
        Ok(vec![command; self.processes as usize])
    }
}

/// The pools an application declares, with their commands.
///
/// Reach it through [`Pulse::supervisors`](crate::Pulse::supervisors).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Supervisors {
    pools: Vec<SupervisorPool>,
}

impl Supervisors {
    /// No pools.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a pool.
    ///
    /// # Errors
    ///
    /// [`PulseError::InvalidInput`] when the pool is invalid or
    /// its name is already taken.
    pub fn with_pool(mut self, pool: SupervisorPool) -> Result<Self, PulseError> {
        pool.validate()?;
        if self.pools.iter().any(|existing| existing.name == pool.name) {
            return Err(PulseError::InvalidInput(format!(
                "a supervisor pool named {} already exists",
                pool.name
            )));
        }
        self.pools.push(pool);
        Ok(self)
    }

    /// The declared pools.
    #[must_use]
    pub fn pools(&self) -> &[SupervisorPool] {
        &self.pools
    }

    /// Every pool's commands, by pool name, for a process manager
    /// configuration or a deployment checklist.
    ///
    /// # Errors
    ///
    /// [`PulseError::InvalidInput`] when a pool is invalid.
    pub fn commands(&self) -> Result<Vec<(String, Vec<String>)>, PulseError> {
        self.pools
            .iter()
            .map(|pool| Ok((pool.name.clone(), pool.commands()?)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_renders_worker_commands() {
        let pool = SupervisorPool::new("emails", "database")
            .queues(&["high", "emails"])
            .processes(3)
            .concurrency(2);
        assert_eq!(
            pool.command().unwrap(),
            "queue:work database --queue=high,emails --concurrency=2"
        );
        assert_eq!(pool.commands().unwrap().len(), 3);
    }

    #[test]
    fn pool_refuses_flag_smuggling() {
        let pool = SupervisorPool::new("x", "database --stop-when-empty");
        assert!(pool.validate().is_err());
        let pool = SupervisorPool::new("x", "database").queues(&["a;rm -rf /"]);
        assert!(pool.validate().is_err());
        let pool = SupervisorPool::new("x", "database").processes(0);
        assert!(pool.validate().is_err());
    }
}
