use crate::contract;

contract! {
    /// What can be opened outside the window. The host knows where each one is, so a window never
    /// names an address or a path.
    #[derive(Copy, Eq)]
    #[serde(rename_all = "camelCase")]
    pub enum HelpPlace {
        Guide,
        Releases,
        /// The page for a new report. It is empty: the person pastes what they want to share.
        Problem,
        /// The file Mirno writes about its own work, shown in its folder.
        LogFile,
    }
}

contract! {
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
    pub enum UpdateCheck {
        /// Nothing newer is there.
        Newest,
        Available { version: String },
    }
}

contract! {
    /// What a person picked in the menu bar of the system. The window does it.
    #[derive(Copy, Eq)]
    #[serde(rename_all = "camelCase")]
    pub enum MenuAction { CheckForUpdate, ReportProblem, ShowShortcuts }
}
