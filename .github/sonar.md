# SonarQube Cloud

## Enable analysis

- Import `casparbreloh/csee-hackathon` into the repository owner’s [SonarQube Cloud](https://sonarcloud.io/) organization and keep the GitHub binding. A GitHub repository admin may need to grant the SonarQube Cloud app access.
- Disable Automatic Analysis in SonarQube Cloud so [GitHub Actions](workflows/ci.yml) can submit analysis with coverage.
- In GitHub **Settings → Secrets and variables → Actions**, add the `SONAR_TOKEN` repository secret from an account authorized to analyze Carry. Then set `SONAR_ORGANIZATION` and `SONAR_PROJECT_KEY` to the values shown in SonarQube Cloud. Do not reuse tokens from unrelated projects.
- Run **CI** on `main` and verify the analysis, imported coverage, and quality gate in SonarQube Cloud. Do not require the Sonar job on PRs: it only runs on `main`.

## What runs

- Coverage collection and Sonar analysis run only on pushes or manual dispatches on `main`, when Sonar is configured. Linux runs the workspace tests once with `cargo-llvm-cov` and runs doctests separately.
- PRs and other runs without Sonar use ordinary Linux tests, without installing coverage tools, generating or uploading LCOV, or scanning. macOS always runs ordinary workspace tests without instrumentation.
- Linux CI caches instrumented dependencies separately from ordinary Cargo artifacts. It uploads `sonar-rust-lcov` with repository-relative paths before the scan, so the report is available even if the gate fails.
- The scanner downloads the report after Linux and macOS CI pass. Only the scan job receives the Sonar token.
- [Sonar coverage scope](../sonar-project.properties) still excludes `crates/desktop/src/macos/**` from coverage only. Linux cannot exercise macOS-only code; use the [local native coverage procedure](../e2e/README.md#measure-native-rust-coverage) on a dedicated Mac when needed. Inspector and live desktop scenarios do not contribute to CI coverage.
- The scan job waits for the quality gate and fails if the gate fails. This alone does not block merges; required checks are configured separately in GitHub.
