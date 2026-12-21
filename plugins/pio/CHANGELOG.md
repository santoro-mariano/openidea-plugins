# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.2](https://github.com/santoro-mariano/openidea-plugins/compare/pio-assembly-v0.1.1...pio-assembly-v0.1.2) - 2026-12-21

### Added

- *(branding)* unify Marketplace icons with the Graphite template

## [0.1.1](https://github.com/santoro-mariano/openidea-plugins/compare/pio-assembly-v0.1.0...pio-assembly-v0.1.1) - 2026-12-21

### Added

- *(plugins)* show versioned release notes in What's New

## [0.1.0](https://github.com/santoro-mariano/openidea-plugins/releases/tag/pio-assembly-v0.1.0) - 2026-12-20

### Added

- Highlight PIO instructions, labels, registers and directives in `.pio` files.
- Complete operands and jump targets in the current program. Go to Definition
  resolves local labels even when several programs use the same name.
- Hover over instructions for descriptions and cycle counts with literal delays.
  Counts exclude stalls.
- Flag duplicate symbols, unresolved jump targets, invalid SET destinations
  and out-of-range literal values for SET, side-set and delays.
