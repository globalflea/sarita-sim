// Copyright (c) 2026 the Sarita project authors

//! Hand-written option parsing: `--name value`,
//! `--name=value` and the flag `--json`. Unknown options and bad values are usage errors.

use crate::CliError;
use std::collections::BTreeMap;
use std::str::FromStr;

/// A command's parsed options.
#[derive(Debug, Default)]
pub struct Args {
    /// `--json`: one JSON object instead of text.
    pub json: bool,
    values: BTreeMap<String, String>,
}

impl Args {
    /// Parses `arguments`, accepting the value options `known` (names without `--`) and `--json`.
    pub fn parse(arguments: &[String], known: &[&str]) -> Result<Self, CliError> {
        let mut args = Self::default();
        let mut iter = arguments.iter();
        while let Some(argument) = iter.next() {
            if argument == "--json" {
                args.json = true;
                continue;
            }
            let Some(option) = argument.strip_prefix("--") else {
                return Err(CliError::Usage(format!("unexpected argument '{argument}'")));
            };
            let (name, value) = match option.split_once('=') {
                Some((name, value)) => (name, value.to_owned()),
                None => {
                    let value = iter
                        .next()
                        .ok_or_else(|| CliError::Usage(format!("--{option} needs a value")))?;
                    (option, value.clone())
                }
            };
            if !known.contains(&name) {
                return Err(CliError::Usage(format!("unknown option --{name}")));
            }
            args.values.insert(name.to_owned(), value);
        }
        Ok(args)
    }

    /// The value of `--name`, or `default`.
    pub fn get<T: FromStr>(&self, name: &str, default: T) -> Result<T, CliError> {
        match self.values.get(name) {
            None => Ok(default),
            Some(text) => text
                .parse()
                .map_err(|_| CliError::Usage(format!("bad value '{text}' for --{name}"))),
        }
    }

    /// The comma-separated list of `--name`, or `default`; an empty list is a usage error.
    pub fn list<T: FromStr + Clone>(&self, name: &str, default: &[T]) -> Result<Vec<T>, CliError> {
        let Some(text) = self.values.get(name) else {
            return Ok(default.to_vec());
        };
        let items = text
            .split(',')
            .map(|item| {
                item.trim()
                    .parse()
                    .map_err(|_| CliError::Usage(format!("bad value '{item}' in --{name}")))
            })
            .collect::<Result<Vec<T>, _>>()?;
        if items.is_empty() {
            return Err(CliError::Usage(format!("--{name} is empty")));
        }
        Ok(items)
    }

    /// The value of `--name` as a positive integer, or `default`.
    pub fn positive(&self, name: &str, default: u64) -> Result<u64, CliError> {
        let value = self.get(name, default)?;
        if value == 0 {
            return Err(CliError::Usage(format!("--{name} must be at least 1")));
        }
        Ok(value)
    }
}
