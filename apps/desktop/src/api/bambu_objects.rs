//! What a sliced file has on its plates, kept when it is sent to a Bambu Lab
//! printer: without it nobody could say which object the printer means by a
//! number (`ultranet::sent_parts`).

use std::path::Path;

use crate::ultranet::sent_parts::{SentJob, SentPart};

/// The plates of the file at `path`, which goes to the printer as `name`,
/// to be printed now (`started`) or only kept there. None of one that cannot
/// be read: it is sent all the same.
pub(super) fn of_file(path: &Path, dev_id: &str, name: &str, started: bool) -> Vec<SentJob> {
    let file = edge_3mf::sent_file(path).unwrap_or_default();
    let bed = file.bed;
    (file.plates.into_iter())
        .map(|plate| SentJob {
            dev_id: dev_id.to_owned(),
            name: name.to_owned(),
            plate: plate.plate,
            started,
            labelled: plate.labelled,
            layers: plate.layers,
            bed,
            parts: (plate.objects.into_iter())
                .map(|object| SentPart {
                    number: object.number.into(),
                    name: object.name,
                    outline: object.outline,
                })
                .collect(),
            ..SentJob::default()
        })
        .collect()
}
