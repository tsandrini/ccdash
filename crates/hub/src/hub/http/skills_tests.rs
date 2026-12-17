use super::skills_for;
use crate::model::{Skill, SkillScope};

fn skill(command: &str, scope: SkillScope, workspace: Option<&str>) -> Skill {
    Skill {
        command: command.into(),
        description: String::new(),
        scope,
        workspace: workspace.map(str::to_owned),
    }
}

#[test]
fn a_composer_sees_its_workspace_s_skills_only() {
    let all = vec![
        skill("sys-operativa", SkillScope::Workspace, Some("meteopress")),
        skill("retro", SkillScope::User, None),
        skill("ccdash:wrap-up", SkillScope::Plugin, None),
        skill("nixvim", SkillScope::Workspace, Some("tsandrini")),
    ];
    let names = |ws: Option<&str>| -> Vec<String> {
        skills_for(all.clone(), ws)
            .into_iter()
            .map(|s| s.command)
            .collect()
    };
    assert_eq!(
        names(Some("meteopress")),
        ["ccdash:wrap-up", "retro", "sys-operativa"]
    );
    assert_eq!(names(None), ["ccdash:wrap-up", "retro"]);
}
