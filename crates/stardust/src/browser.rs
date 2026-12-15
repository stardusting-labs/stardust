#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenOutcome {
    Opened,
    DemoBlocked,
    Failed,
}

pub fn open(url: &str, demo: bool) -> OpenOutcome {
    guard(url, demo, |url| {
        open::that(url).map_err(|err| err.to_string())
    })
}

pub fn open_detached(url: &str, demo: bool) -> OpenOutcome {
    guard(url, demo, |url| {
        open::that_detached(url).map_err(|err| err.to_string())
    })
}

fn guard(url: &str, demo: bool, launch: impl FnOnce(&str) -> Result<(), String>) -> OpenOutcome {
    if demo {
        return OpenOutcome::DemoBlocked;
    }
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
    fn demo_never_calls_the_browser_launcher() {
        let called = Cell::new(false);

        let outcome = guard("https://helloorbit.app/findings", true, |_| {
            called.set(true);
            Ok(())
        });

        assert_eq!(outcome, OpenOutcome::DemoBlocked);
        assert!(!called.get());
    }

    #[test]
    fn outside_demo_the_browser_launcher_runs_once() {
        let called = Cell::new(0);

        let outcome = guard("https://helloorbit.app/findings", false, |url| {
            called.set(called.get() + 1);
            assert_eq!(url, "https://helloorbit.app/findings");
            Ok(())
        });

        assert_eq!(outcome, OpenOutcome::Opened);
        assert_eq!(called.get(), 1);
    }
}
