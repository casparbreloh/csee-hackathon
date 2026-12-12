use super::{
    super::{
        Result, Settled,
        offer::{Staged, bundle, offered},
        proposal,
        ui::{Area, frontmost},
    },
    Watch,
};
use carry_agent::Plan;
use carry_desktop::shell::Trigger;
use objc2::MainThreadMarker;
use std::{fs, path::Path};

pub(super) struct Scenarios {
    plans: Vec<Plan>,
    trigger: Trigger<usize>,
    skipped: Option<String>,
}

pub(super) struct Due {
    staged: Staged,
    areas: Vec<Option<Area>>,
}

fn files(path: &str) -> Result<Vec<String>> {
    if !Path::new(path).is_dir() {
        return Ok(vec![path.to_owned()]);
    }
    let mut found = fs::read_dir(path)?
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .map(|path| path.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    found.sort();
    Ok(found)
}

pub(super) fn open(paths: &[String]) -> Result<Scenarios> {
    let mut plans = Vec::new();
    for path in paths {
        for file in files(path)? {
            let plan = offered(proposal(&file)?)?;
            let change = plan
                .changes
                .iter()
                .find(|change| change.target.in_place())
                .ok_or_else(|| format!("{file} has no change to show in place"))?;
            println!("Watching for {} · {}", change.app, change.summary);
            plans.push(plan);
        }
    }
    if plans.is_empty() {
        return Err("No scenarios to watch for".into());
    }
    Ok(Scenarios {
        plans,
        trigger: Trigger::default(),
        skipped: None,
    })
}

impl Scenarios {
    fn ready(plan: &Plan) -> Result<Option<Due>> {
        let Some(app) = plan
            .changes
            .iter()
            .find(|change| change.target.in_place())
            .and_then(|change| bundle(&change.app))
        else {
            return Ok(None);
        };
        if !frontmost(&app) {
            return Ok(None);
        }
        let mut staged = Staged::new(plan.clone())?;
        Ok(staged.ready()?.map(|areas| Due { staged, areas }))
    }

    fn skip(&mut self, reason: String) {
        if self.skipped.as_ref() != Some(&reason) {
            println!("Not due: {reason}");
            self.skipped = Some(reason);
        }
    }
}

impl Watch for Scenarios {
    type Due = Due;

    async fn due(&mut self) -> Result<Option<Due>> {
        let mut found = None;
        for index in 0..self.plans.len() {
            match Self::ready(&self.plans[index]) {
                Ok(Some(due)) => {
                    found = Some((index, due));
                    break;
                }
                Ok(None) => {}
                Err(error) => self.skip(error.to_string()),
            }
        }
        let fired = self.trigger.due(found.as_ref().map(|(index, _)| *index));
        Ok(fired.and(found).map(|(_, due)| due))
    }

    fn rearm(&mut self) {
        self.trigger.rearm();
    }

    async fn offer(&mut self, due: Due, mtm: MainThreadMarker) -> Result<Option<Settled>> {
        self.skipped = None;
        due.staged.present(due.areas, mtm).await
    }
}
