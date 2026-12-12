use carry::{Agent, Decision, Surface, adapters::Browser};
use std::io::{self, BufRead};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let name = std::env::args().nth(1).unwrap();
    assert!(name.starts_with("carry-e2e-"));
    let mut surface = Browser::new(&name, None, vec![]).unwrap();
    let mut agent = Agent::default();
    let mut lines = io::stdin().lock().lines();
    while let Some(line) = lines.next() {
        match line.unwrap().as_str() {
            "read" => println!(
                "{}",
                serde_json::to_string(&surface.read().unwrap()).unwrap()
            ),
            "watch" => match agent.observe(&mut surface).await.unwrap() {
                Some(Decision::Offer(review)) => {
                    println!(
                        "{}",
                        serde_json::json!({"changes":review.changes(),"runs":review.runs()})
                    );
                    let shown = review.show();
                    let trace = match lines.next().unwrap().unwrap().as_str() {
                        "tab" => shown.accept().into_trace(),
                        "escape" => shown.dismiss(),
                        _ => panic!(),
                    };
                    println!("{}", trace.json());
                }
                Some(Decision::Quiet(_)) => println!("quiet"),
                Some(Decision::Failed(_)) => panic!(),
                None => println!("pending"),
            },
            _ => panic!(),
        }
    }
}
