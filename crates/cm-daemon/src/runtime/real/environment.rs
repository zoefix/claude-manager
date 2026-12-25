//! An account's time zone and locale inside Linux.

use cm_model::Instance;
use cm_proto::ApiError;

use super::{RealAccount, mapping};
use crate::region::todays_name;

impl RealAccount {
    /// Applies the account's time zone and locale at once while Linux runs (new sessions see
    /// them), and keeps them for the next start otherwise. Linux refusing one it doesn't know
    /// is `invalid_timezone` or `invalid_locale`.
    pub(crate) async fn set_environment(&self, instance: &Instance) -> Result<(), ApiError> {
        let environment = &instance.environment;
        self.runtime
            .set_environment(
                todays_name(environment.timezone.as_str()),
                environment.locale.as_str(),
            )
            .await
            .map_err(|error| mapping::instance_error(error, &self.command()))
    }

    /// Whether the running Linux goes by the account's time zone.
    pub(crate) fn has_timezone(&self) -> bool {
        self.runtime.has_timezone()
    }
}
