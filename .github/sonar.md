# SonarQube Cloud

## Enable analysis

- Import `casparbreloh/csee-hackathon` into the repository owner’s [SonarQube Cloud](https://sonarcloud.io/) organization and keep the GitHub binding for PR decoration. A GitHub repository admin may need to grant the SonarQube Cloud app access.
- Disable Automatic Analysis in SonarQube Cloud so [GitHub Actions](workflows/ci.yml) can submit analysis with coverage.
- In GitHub **Settings → Secrets and variables → Actions**, add the `SONAR_TOKEN` repository secret from an account authorized to analyze Carry. Then set `SONAR_ORGANIZATION` and `SONAR_PROJECT_KEY` to the values shown in SonarQube Cloud. Do not reuse tokens from unrelated projects.
- Run **CI** on `main` and verify the analysis, imported coverage, and quality gate in SonarQube Cloud. Check PR decoration on a same-repository PR targeting `main` before making the gate a required check.

## What runs

- The scan waits for Linux and macOS CI. It runs on pushes or manual dispatches on `main` and same-repository PRs targeting `main`. Fork PRs still run ordinary CI without Sonar credentials.
- [Analysis scope](../sonar-project.properties) is exclusion-based. The macOS scan job runs the Rust workspace scenarios with `cargo-llvm-cov` so the report includes the native desktop crate rather than its Linux stub. Inspector and live desktop scenarios do not contribute to Sonar coverage.
- Download `sonar-rust-lcov` from the GitHub Actions run’s **Artifacts** section. The job uploads the report before scanning, so a failed quality gate does not hide it.
- The scan job waits for the quality gate and fails if the gate fails. This alone does not block merges; required checks are configured separately in GitHub.
