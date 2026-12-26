//! What a person calls the areas of a map.

use crate::{
    Service,
    util::{invalid, is_unsafe_char},
};
use mirno_contracts::{AreaName, ConnectionId, ServiceError, defaults};

impl Service {
    pub(super) async fn area_names(
        &self,
        connection: ConnectionId,
    ) -> Result<Vec<AreaName>, ServiceError> {
        self.runtime(&connection)?;
        self.db(move |db| db.area_names(&connection)).await
    }

    /// Replaces the names given for these tables, and leaves the others.
    pub(super) async fn name_areas(
        &self,
        connection: ConnectionId,
        names: Vec<AreaName>,
    ) -> Result<Vec<AreaName>, ServiceError> {
        self.runtime(&connection)?;
        let given = names
            .into_iter()
            .map(checked)
            .collect::<Result<Vec<_>, _>>()?;
        let most = defaults().limits.area_names.kept_max;
        let kept = self
            .db(move |db| {
                db.transaction(|db| {
                    let mut kept = db.area_names(&connection)?;
                    for new in given {
                        kept.retain(|old| old.table != new.table);
                        if !new.name.is_empty() {
                            kept.push(new);
                        }
                    }
                    if kept.len() > most {
                        return Ok(None);
                    }
                    db.set_area_names(&connection, &kept)?;
                    Ok(Some(kept))
                })
            })
            .await?;
        kept.ok_or_else(|| {
            invalid(format!(
                "A connection keeps up to {most} names of areas. Remove one first."
            ))
        })
    }
}

fn checked(given: AreaName) -> Result<AreaName, ServiceError> {
    let most = defaults().limits.area_names.name_max_chars;
    let name = given.name.trim().to_owned();
    if name.chars().count() > most {
        return Err(invalid(format!(
            "The name of an area can have up to {most} characters."
        )));
    }
    if name.contains(is_unsafe_char) {
        return Err(invalid(
            "The name of an area cannot have hidden characters or line breaks.",
        ));
    }
    Ok(AreaName { name, ..given })
}
