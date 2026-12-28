use super::*;
use std::collections::HashSet;

// A missing pageInfo must not turn a partial result into permission to create.
#[derive(Deserialize)]
struct Batch<T> {
    nodes: Vec<T>,
    #[serde(rename = "pageInfo")]
    page: Cursor,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cursor {
    has_next_page: bool,
    end_cursor: Option<String>,
}

impl Cursor {
    fn next(self, seen: &mut HashSet<String>) -> Result<Option<String>, ApiError> {
        if !self.has_next_page {
            return Ok(None);
        }
        let cursor = self
            .end_cursor
            .filter(|c| !c.is_empty() && seen.insert(c.clone()))
            .ok_or_else(|| ApiError::Decode("missing or repeated pagination cursor".into()))?;
        Ok(Some(cursor))
    }
}

#[derive(Deserialize)]
struct Links {
    #[serde(flatten)]
    issue: Endpoint,
    outgoing: Option<Batch<Edge>>,
    incoming: Option<Batch<Edge>>,
}
#[derive(Deserialize)]
struct Edge {
    #[serde(rename = "type")]
    kind: String,
    peer: Endpoint,
}

const LINKS: &str = r#"query IssueRelations($id: String!, $out: String, $inc: String, $forward: Boolean!, $back: Boolean!) {
 issue(id: $id) {
    id identifier
    outgoing: relations(first: 50, after: $out) @include(if: $forward) {
        nodes { type peer: relatedIssue { id identifier } } pageInfo { hasNextPage endCursor }
    }
    incoming: inverseRelations(first: 50, after: $inc) @include(if: $back) {
        nodes { type peer: issue { id identifier } } pageInfo { hasNextPage endCursor }
    }
 }
}"#;

impl LinearClient {
    pub async fn project_matches(
        &self,
        term: &str,
        archived: bool,
        team: Option<&TeamId>,
    ) -> Result<Vec<ProjectMatch>, ApiError> {
        #[derive(Deserialize)]
        struct Results {
            projects: Batch<ProjectMatch>,
        }
        let mut filter = json!({"name":{"containsIgnoreCase":term}});
        if let Some(team) = team {
            filter["teams"] = json!({"some":{"id":{"eq":team}}});
        }
        let mut after = None;
        let mut seen = HashSet::new();
        let mut found = Vec::new();
        loop {
            let results: Results = self.query(r#"query ProjectMatches($filter: ProjectFilter!, $archived: Boolean!, $after: String) {
                projects(first: 50, after: $after, filter: $filter, includeArchived: $archived) {
                    nodes { id name url archivedAt } pageInfo { hasNextPage endCursor }
                }
            }"#,json!({"filter":filter,"archived":archived,"after":after})).await?;
            found.extend(results.projects.nodes);
            after = results.projects.page.next(&mut seen)?;
            if after.is_none() {
                return Ok(found);
            }
        }
    }

    pub async fn relations(&self, id: &IssueId) -> Result<(Endpoint, Vec<Relation>), ApiError> {
        #[derive(Deserialize)]
        struct Resp {
            issue: Links,
        }
        let mut rows = Vec::new();
        let mut seen = [HashSet::new(), HashSet::new()];
        let mut after: [Option<String>; 2] = [None, None];
        let mut active = [true, true];
        let mut first: Option<Endpoint> = None;
        loop {
            let resp: Resp = self.query(LINKS,json!({"id":id,"out":after[0],"inc":after[1],"forward":active[0],"back":active[1]})).await?;
            let Links {
                issue,
                outgoing,
                incoming,
            } = resp.issue;
            if first.as_ref().is_some_and(|f| f.id != issue.id) {
                return Err(ApiError::Decode("issue changed during pagination".into()));
            }
            first.get_or_insert_with(|| issue.clone());
            for (i, batch) in [outgoing, incoming].into_iter().enumerate() {
                if !active[i] {
                    continue;
                }
                let batch =
                    batch.ok_or_else(|| ApiError::Decode("missing issue relations".into()))?;
                for edge in batch.nodes {
                    let kind = if i == 1 && edge.kind == "blocks" {
                        "blocked by".into()
                    } else {
                        edge.kind
                    };
                    rows.push(Relation {
                        kind,
                        peer: edge.peer,
                        incoming: i == 1,
                    });
                }
                after[i] = batch.page.next(&mut seen[i])?;
                active[i] = after[i].is_some();
            }
            if !active.contains(&true) {
                return Ok((issue, rows));
            }
        }
    }

    pub async fn link(
        &self,
        id: &IssueId,
        other: &IssueId,
        kind: LinkKind,
    ) -> Result<(Relation, bool), ApiError> {
        #[derive(Deserialize)]
        struct Resp {
            issue: Endpoint,
        }
        let (issue, rows) = self.relations(id).await?;
        let Resp { issue: peer } = self
            .query(
                "query RelationPeer($id: String!) { issue(id: $id) { id identifier } }",
                json!({"id":other}),
            )
            .await?;
        if peer.id == issue.id {
            return Err(ApiError::Rejected("An issue cannot link to itself"));
        }
        if let Some(row) = rows
            .into_iter()
            .find(|r| r.peer.id == peer.id && r.kind == kind.name())
        {
            return Ok((row, false));
        }
        let (from, to, ty) = match kind {
            LinkKind::BlockedBy => (&peer.id, &issue.id, "blocks"),
            _ => (&issue.id, &peer.id, kind.name()),
        };
        self.mutate("mutation LinkIssues($input: IssueRelationCreateInput!) { issueRelationCreate(input: $input) { success } }",json!({"input":{"issueId":from,"relatedIssueId":to,"type":ty}}),"issueRelationCreate","Linear refused the issue relation").await?;
        Ok((
            Relation {
                kind: kind.name().into(),
                peer,
                incoming: kind == LinkKind::BlockedBy,
            },
            true,
        ))
    }
}
