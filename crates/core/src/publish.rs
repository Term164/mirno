//! What the service tells every open window.

use crate::{Service, runtime::ConnRuntime};
use mirno_contracts::{
    AgentEvent, Artifact, Grant, Project, Proposal, QueryEvent, Receipt, ServiceEvent,
    ThreadSummary,
};

impl Service {
    pub(crate) async fn publish_agent(&self, event: AgentEvent) {
        self.hub.broadcast(ServiceEvent::Agent { event }).await;
    }

    pub(crate) async fn publish_artifact(&self, artifact: &Artifact) {
        let artifact = artifact.clone();
        self.hub
            .broadcast(ServiceEvent::Artifact { artifact })
            .await;
    }

    /// Asks the window to come forward with this tab.
    pub(crate) async fn publish_artifact_request(&self, artifact: &Artifact) {
        let artifact = artifact.clone();
        self.hub
            .broadcast(ServiceEvent::ArtifactRequested { artifact })
            .await;
    }

    pub(crate) async fn publish_connection(&self, rt: &ConnRuntime) {
        let connection = rt.view();
        self.hub
            .broadcast(ServiceEvent::Connection { connection })
            .await;
    }

    /// Asks the window to come forward with this connection.
    pub(crate) async fn publish_connection_request(&self, rt: &ConnRuntime) {
        let connection = rt.view();
        self.hub
            .broadcast(ServiceEvent::ConnectionRequested { connection })
            .await;
    }

    pub(crate) async fn publish_grant(&self, grant: &Grant) {
        let grant = grant.clone();
        self.hub.broadcast(ServiceEvent::Grant { grant }).await;
    }

    pub(crate) async fn publish_project(&self, project: &Project) {
        let project = project.clone();
        self.hub.broadcast(ServiceEvent::Project { project }).await;
    }

    pub(crate) async fn publish_proposal(&self, proposal: &Proposal) {
        let proposal = Box::new(proposal.clone());
        self.hub
            .broadcast(ServiceEvent::Proposal { proposal })
            .await;
    }

    pub(crate) async fn publish_providers(&self) {
        let providers = self.providers.list();
        self.hub
            .broadcast(ServiceEvent::Providers { providers })
            .await;
    }

    pub(crate) async fn publish_query(&self, event: QueryEvent) {
        self.hub.broadcast(ServiceEvent::Query { event }).await;
    }

    pub(crate) async fn publish_receipt(&self, receipt: &Receipt) {
        let receipt = receipt.clone();
        self.hub.broadcast(ServiceEvent::Receipt { receipt }).await;
    }

    pub(crate) async fn publish_thread(&self, thread: &ThreadSummary) {
        let thread = thread.clone();
        self.hub.broadcast(ServiceEvent::Thread { thread }).await;
    }
}
