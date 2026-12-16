#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenOutcome {
    Opened,
    Failed,
}

pub fn open(url: &str) -> OpenOutcome {
    guard(url, |url| open::that(url).map_err(|err| err.to_string()))
}

pub fn open_detached(url: &str) -> OpenOutcome {
    guard(url, |url| {
        open::that_detached(url).map_err(|err| err.to_string())
    })
}

fn guard(url: &str, launch: impl FnOnce(&str) -> Result<(), String>) -> OpenOutcome {
    match launch(url) {
        Ok(()) => OpenOutcome::Opened,
        Err(err) => {
            eprintln!("stardust: could not open the browser: {err}");
            OpenOutcome::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{guard, OpenOutcome};
    use std::cell::Cell;

    #[test]
    fn the_browser_launcher_runs_once() {
        let called = Cell::new(0);

        let outcome = guard("https://helloorbit.app/findings", |url| {
            called.set(called.get() + 1);
            assert_eq!(url, "https://helloorbit.app/findings");
            Ok(())
        });

        assert_eq!(outcome, OpenOutcome::Opened);
        assert_eq!(called.get(), 1);
    }

    #[test]
    fn a_failed_launch_is_reported() {
        let outcome = guard("https://helloorbit.app/findings", |_| {
            Err("no browser".to_string())
        });

        assert_eq!(outcome, OpenOutcome::Failed);
    }
}
