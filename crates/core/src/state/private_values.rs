use crate::util::Guard;
use mirno_contracts::{Artifact, ArtifactId, QueryParam};
use std::{collections::HashMap, sync::Mutex};

/// An artifact's draft (`None`) or one of its versions.
type Place = (ArtifactId, Option<u32>);

/// Bound values on production-like targets. They live here for the life of the process only.
#[derive(Default)]
pub(crate) struct PrivateValues {
    map: Mutex<HashMap<Place, Vec<QueryParam>>>,
}

impl PrivateValues {
    pub(crate) fn remember(
        &self,
        artifact: &ArtifactId,
        version: Option<u32>,
        params: &[QueryParam],
    ) {
        if params.iter().any(|p| p.value.is_some()) {
            self.map
                .guard()
                .insert((artifact.clone(), version), params.to_vec());
        }
    }

    /// Puts the values back into an artifact that was stored without them.
    pub(crate) fn fill(&self, artifact: &mut Artifact) {
        let map = self.map.guard();
        let fill = |version: Option<u32>, params: &mut Vec<QueryParam>| {
            if let Some(values) = map.get(&(artifact.id.clone(), version))
                && values.len() == params.len()
            {
                params.clone_from(values);
            }
        };
        fill(None, &mut artifact.draft_params);
        for version in &mut artifact.versions {
            fill(Some(version.version), &mut version.params);
        }
    }
}
