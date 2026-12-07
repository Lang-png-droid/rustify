use std::io;
use std::net::{Ipv4Addr, TcpListener};

/// Port held for the whole process lifetime to keep a single Rustify instance.
pub const PORT: u16 = 64719;

/// Single-instance guard: holds a loopback listening socket until dropped.
pub struct InstanceLock {
    _listener: TcpListener,
}

impl InstanceLock {
    pub fn acquire(port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        Ok(Self {
            _listener: listener,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    /// A second process must not be able to claim the same instance port.
    #[test]
    fn second_acquire_fails_until_the_first_is_dropped() {
        let probe = TcpListener::bind(("127.0.0.1", 0)).expect("probe bind");
        let port = probe.local_addr().expect("probe addr").port();
        drop(probe);

        let first = InstanceLock::acquire(port).expect("first acquire must succeed");
        assert!(
            InstanceLock::acquire(port).is_err(),
            "second acquire must fail while the first is held"
        );

        drop(first);
        InstanceLock::acquire(port).expect("acquire must succeed after the first is dropped");
    }
}
