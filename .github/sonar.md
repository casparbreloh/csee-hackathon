# SonarQube Cloud

## Enable analysis

- Import `casparbreloh/csee-hackathon` into the repository owner’s [SonarQube Cloud](https://sonarcloud.io/) organization and keep the GitHub binding for PR decoration. A GitHub repository admin may need to grant the SonarQube Cloud app access.
- Disable Automatic Analysis in SonarQube Cloud so [GitHub Actions](workflows/ci.yml) can submit analysis with coverage.
- In GitHub **Settings → Secrets and variables → Actions**, add the `SONAR_TOKEN` repository secret from an account authorized to analyze Carry. Then set `SONAR_ORGANIZATION` and `SONAR_PROJECT_KEY` to the values shown in SonarQube Cloud. Do not reuse tokens from unrelated projects.
- Run **CI** on `main` and verify the analysis, imported coverage, and quality gate in SonarQube Cloud. Check PR decoration on a same-repository PR targeting `main` before making the gate a required check.

## What runs

- On pushes or manual dispatches on `main` and same-repository PRs targeting `main`, macOS CI runs the workspace tests once with `cargo-llvm-cov` when Sonar is configured. Doctests run separately. Fork PRs and runs without Sonar keep the ordinary test step.
- macOS CI caches instrumented dependencies separately from ordinary Cargo artifacts. Its LCOV report uses repository-relative paths and includes native desktop code rather than the Linux stub. Inspector and live desktop scenarios do not contribute to the report.
- The Linux scanner downloads that report after Linux and macOS CI pass. Only the scan job receives the Sonar token.
- [Sonar coverage scope](../sonar-project.properties) excludes only `crates/desktop/src/macos/**` until the [live desktop scenarios](../e2e/README.md#measure-native-rust-coverage) can run in CI on a dedicated macOS session. Those files still receive static analysis and remain in the full LCOV artifact.
- Download `sonar-rust-lcov` from the GitHub Actions run’s **Artifacts** section. macOS CI uploads the report before scanning, so a failed quality gate does not hide it.
- The scan job waits for the quality gate and fails if the gate fails. This alone does not block merges; required checks are configured separately in GitHub.
