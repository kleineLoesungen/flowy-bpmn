# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Store API: create processes, save BPMN drafts, check them (`/validate`) and deploy them as immutable, numbered versions. Only admins (`ADMIN_GROUP`) may model and deploy; every signed-in user can read processes and versions.
- BPMN validation of the supported subset with a list of all problems, each with element id and code.
- Project skeleton: Caddy gateway with oauth2-proxy login and API key check, optional Pocket ID and PostgreSQL, editor with an empty BPMN diagram, Store, Engine and MCP services with `/health`.
