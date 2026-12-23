//! What a filament is called in a message. Where filaments are put on other
//! tools than their own the job's numbers are the tools'
//! (`crate::tool_space`); a person knows a filament by the project's number.

/// Which tool each filament is on, both from 0 ([`crate::Job::tools`]); none
/// where every one is on its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct Names<'a>(Option<&'a [usize]>);

impl<'a> Names<'a> {
    pub fn new(tools: Option<&'a [usize]>) -> Self {
        Self(tools)
    }

    /// The project's number, from 1, of the job's filament `slot`, from 1.
    pub fn of(self, slot: usize) -> usize {
        (self.0)
            .and_then(|tools| tools.iter().position(|tool| tool + 1 == slot))
            .map_or(slot, |filament| filament + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_filament_keeps_its_own_number() {
        // Filaments 1 and 3 have changed places.
        let names = Names::new(Some(&[2, 1, 0]));
        assert_eq!([1, 2, 3].map(|slot| names.of(slot)), [3, 2, 1]);
        // A tool no filament is on, and a job as it is.
        assert_eq!(names.of(4), 4);
        assert_eq!(Names::default().of(2), 2);
    }
}
