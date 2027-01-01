use crate::error::StudioError;
use domain_project::{
    ActorContext, CreateLaneCommand, CreateProjectCommand, InMemoryLaneService,
    InMemoryProjectService, Lane, LaneCommandPort, LaneQueryPort, ListLanesQuery, Project,
    ProjectCommandPort, ProjectPolicy, ReplaceProjectPolicyCommand,
};
use domain_workflow::{
    CreateWorkflowCommand, Guard, InMemoryWorkflowRepository, InMemoryWorkflowService,
    StateCategory, Transition, TransitionTrigger, Workflow, WorkflowCommandPort, WorkflowRepository,
    WorkflowState, WorkflowStateId,
};
use std::sync::Arc;
use uuid::Uuid;

/// Names of the five CAD production Lanes created in Star `domain-project`.
pub const CAD_LANE_NAMES: [&str; 5] = [
    "01-资料接入",
    "02-AI重建与约束",
    "03-智能标注与明细",
    "04-人工校审与试制",
    "05-出图归档与PLM",
];

/// All project and workflow objects materialized from real Star services.
pub struct StarPmBundle {
    /// CAD project entity from `InMemoryProjectService`.
    pub project: Project,
    /// Effective `ProjectPolicy` (with `merge_gate = true`).
    pub policy: ProjectPolicy,
    /// Sorted Lanes from `InMemoryLaneService`.
    pub lanes: Vec<Lane>,
    /// CAD drafting `Workflow` definition from `InMemoryWorkflowService`.
    pub workflow: Workflow,
    /// Reused project command/query service.
    pub project_svc: InMemoryProjectService,
    /// Reused lane service.
    pub lane_svc: InMemoryLaneService,
    /// Reused workflow service.
    pub wf_svc: InMemoryWorkflowService,
    /// Shared workflow repository (used to fetch instances and histories by id).
    pub wf_repo: Arc<InMemoryWorkflowRepository>,
    /// Tenant UUID shared by Star services.
    pub tenant_id: Uuid,
    /// Workspace UUID.
    pub workspace_id: Uuid,
    /// Actor with `project_admin` / `tenant_admin` roles scoped to the CAD project.
    pub admin_actor: ActorContext,
    /// Agent actor (`developer` role, agent session flag) for automated pipeline steps.
    pub agent_actor: ActorContext,
}

/// Build a `domain_project::TenantId` for workflow-independent calls.
pub fn project_tenant(tenant_id: Uuid) -> domain_project::TenantId {
    domain_project::TenantId::from(tenant_id)
}

fn wf_tenant(tenant_id: Uuid) -> domain_workflow::TenantId {
    domain_workflow::TenantId::from(tenant_id)
}

/// Map a workflow state name to the responsible CAD Lane index (0..=4).
pub fn lane_index_for_state(state: &str) -> usize {
    match state {
        "INTAKE" => 0,
        "RECONSTRUCT" | "REWORK" | "BLOCKED" => 1,
        "VERIFY" => 2,
        "REVIEW" => 3,
        "APPROVED" | "RELEASED" => 4,
        _ => 0,
    }
}

/// Construct real Star `InMemoryProjectService`, `InMemoryLaneService` and `InMemoryWorkflowService`
/// configured for a managed AI CAD drafting project.
pub async fn bootstrap_star_pm(
    tenant_id: Uuid,
    workspace_id: Uuid,
    user_id: Uuid,
) -> Result<StarPmBundle, StudioError> {
    let project_svc = InMemoryProjectService::new();
    let lane_svc = InMemoryLaneService::new();
    let wf_repo = Arc::new(InMemoryWorkflowRepository::new());
    let wf_svc = InMemoryWorkflowService::with_repo(wf_repo.clone() as Arc<dyn WorkflowRepository>);

    let base_admin = ActorContext::new(user_id, tenant_id).with_role("project_admin");
    let admin_for_create = base_admin.clone().with_role("tenant_admin");

    let project = project_svc
        .create_project(
            CreateProjectCommand {
                tenant_id: project_tenant(tenant_id),
                workspace_id: domain_project::WorkspaceId::from(workspace_id),
                slug: "aad-cad-ai".into(),
                display_name: "AAD 智能 CAD 自动制作中心".into(),
                description: "设计图/手画图转工程 CAD、AI 几何规整、人工校审与 CAXA/PLM 归档".into(),
                project_template_id: None,
                actor_user_id: domain_project::UserId::from(user_id),
            },
            &admin_for_create,
        )
        .await
        .map_err(|e| StudioError::Project(e.to_string()))?;

    let admin_actor = admin_for_create.with_project(project.id.as_uuid());
    let agent_actor = ActorContext::new(Uuid::new_v4(), tenant_id)
        .with_role("developer")
        .with_agent_session(true)
        .with_project(project.id.as_uuid());

    for (idx, name) in CAD_LANE_NAMES.iter().enumerate() {
        lane_svc
            .create_lane(
                CreateLaneCommand {
                    tenant_id: project_tenant(tenant_id),
                    project_id: project.id,
                    name: name.to_string(),
                    description: Some(format!("AAD CAD 生产泳道 {idx}（对接 Star 看板与 Lane 管理）")),
                    actor_user_id: domain_project::UserId::from(user_id),
                },
                &admin_actor,
            )
            .await
            .map_err(|e| StudioError::Project(e.to_string()))?;
    }
    let mut lanes = lane_svc
        .list_by_project(
            ListLanesQuery {
                tenant_id: project_tenant(tenant_id),
                project_id: project.id,
            },
            &admin_actor,
        )
        .await
        .map_err(|e| StudioError::Project(e.to_string()))?;
    lanes.sort_by(|a, b| a.name.cmp(&b.name));

    // Build workflow states.
    let make_state = |name: &str, category: StateCategory, initial: bool, terminal: bool| WorkflowState {
        id: WorkflowStateId::new(),
        name: name.to_string(),
        category,
        is_initial: initial,
        is_terminal: terminal,
    };
    let states = vec![
        make_state("INTAKE", StateCategory::Initial, true, false),
        make_state("RECONSTRUCT", StateCategory::Intermediate, false, false),
        make_state("VERIFY", StateCategory::Intermediate, false, false),
        make_state("REVIEW", StateCategory::Intermediate, false, false),
        make_state("APPROVED", StateCategory::Intermediate, false, false),
        make_state("RELEASED", StateCategory::Terminal, false, true),
        make_state("REWORK", StateCategory::Intermediate, false, false),
        make_state("BLOCKED", StateCategory::Intermediate, false, false),
    ];
    let sid = |name: &str| -> WorkflowStateId {
        states.iter().find(|s| s.name == name).map(|s| s.id).unwrap()
    };
    let tr = |from: &str, to: &str, trigger: TransitionTrigger, guard: Option<Guard>| Transition {
        id: domain_workflow::TransitionId::new(),
        from: sid(from),
        to: sid(to),
        trigger,
        guard,
    };
    use TransitionTrigger::{AgentAction, SystemEvent, UserAction};
    let transitions = vec![
        tr("INTAKE", "RECONSTRUCT", AgentAction, None),
        tr("RECONSTRUCT", "VERIFY", AgentAction, None),
        tr("RECONSTRUCT", "BLOCKED", SystemEvent, None),
        tr("VERIFY", "REVIEW", UserAction, Some(Guard::RequireValidation("cad-quality-check".into()))),
        tr("VERIFY", "BLOCKED", SystemEvent, None),
        tr("REVIEW", "APPROVED", UserAction, Some(Guard::RequireApproval)),
        tr("REVIEW", "REWORK", UserAction, Some(Guard::RequireRole("developer".into()))),
        tr("REWORK", "RECONSTRUCT", AgentAction, None),
        tr("BLOCKED", "RECONSTRUCT", AgentAction, None),
        tr("APPROVED", "RELEASED", UserAction, Some(Guard::RequireApproval)),
        tr("APPROVED", "REWORK", UserAction, Some(Guard::RequireRole("developer".into()))),
    ];

    let default_initial_state = sid("INTAKE");
    let workflow = wf_svc
        .create_workflow(
            CreateWorkflowCommand {
                tenant_id: wf_tenant(tenant_id),
                name: "AAD-CAD-出图校审流程-v1".into(),
                states,
                transitions,
                default_initial_state,
            },
            &admin_actor,
        )
        .await
        .map_err(|e| StudioError::Workflow(e.to_string()))?;

    let mut policy = ProjectPolicy::default_for(project.id, project.tenant_id);
    policy.custom_workflow_id = Some(domain_project::WorkflowId::from(workflow.id.as_uuid()));
    policy.merge_gate = true;
    policy.commit_requires_user = true;
    policy.pr_creation_requires_user = true;
    policy.max_runtime_seconds = 1800;
    policy.required_test_passes = 1;
    let policy = project_svc
        .replace_project_policy(
            ReplaceProjectPolicyCommand {
                tenant_id: project_tenant(tenant_id),
                project_id: project.id,
                policy,
                actor_user_id: domain_project::UserId::from(user_id),
            },
            &admin_actor,
        )
        .await
        .map_err(|e| StudioError::Project(e.to_string()))?;

    Ok(StarPmBundle {
        project,
        policy,
        lanes,
        workflow,
        project_svc,
        lane_svc,
        wf_svc,
        wf_repo,
        tenant_id,
        workspace_id,
        admin_actor,
        agent_actor,
    })
}

/// Look up a workflow state id by state name.
pub fn state_id_by_name(workflow: &Workflow, name: &str) -> Option<WorkflowStateId> {
    workflow.states.iter().find(|s| s.name == name).map(|s| s.id)
}

/// Look up a state name by id, fallback to debug string.
pub fn state_name_by_id(workflow: &Workflow, id: WorkflowStateId) -> String {
    workflow
        .states
        .iter()
        .find(|s| s.id == id)
        .map(|s| s.name.clone())
        .unwrap_or_else(|| "UNKNOWN".into())
}

/// Build an ActorContext representing a human reviewer with specific approval rights.
/// Only `lead` / `owner` / `admin` get `project_admin` (satisfying Star's `Guard::RequireApproval`).
pub fn human_actor_for_role(role: &str, tenant_id: Uuid, project_id: Uuid) -> ActorContext {
    let base = ActorContext::new(Uuid::new_v4(), tenant_id).with_project(project_id);
    match role.trim().to_ascii_lowercase().as_str() {
        "owner" | "lead" | "admin" | "project_admin" => base.with_role("project_admin"),
        _ => base,
    }
}
