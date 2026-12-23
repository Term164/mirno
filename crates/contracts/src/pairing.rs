use crate::{ClientId, ProjectId, contract};

contract! {
    /// A program a person paired with Mirno, such as an editor or an agent of its own. Pairing
    /// lets it connect and ask. It reads nothing until a person allows that.
    #[derive(Eq)]
    pub struct PairedClient {
        pub id: ClientId,
        /// The only project whose connections it can see.
        pub project_id: ProjectId,
        pub name: String,
        pub created_at: String,
        /// How many connections it has open now.
        pub sessions: u32,
        /// `None` when Mirno has no link to other programs now.
        pub start: Option<ClientStart>,
    }
}

contract! {
    /// What the program has to start to reach Mirno. It names a file and holds no key.
    #[derive(Eq)]
    pub struct ClientStart { pub program: String, pub arguments: Vec<String> }
}
