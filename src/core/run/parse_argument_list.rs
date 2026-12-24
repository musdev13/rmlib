use serde_json::Value;

use crate::core::run::check_rules_with_features;
use crate::core::run::dto::{JsonArgValue, JsonArgument, LaunchContext};

pub fn parse_argument_list(args_value: &Value, context: &LaunchContext, out: &mut Vec<String>) {
    parse_argument_list_with_features(args_value, context, &[], out);
}

/// Like [`parse_argument_list`], with the launcher features that are switched on.
pub fn parse_argument_list_with_features(
    args_value: &Value,
    context: &LaunchContext,
    features: &[&str],
    out: &mut Vec<String>,
) {
    if let Some(arr) = args_value.as_array() {
        for item in arr {
            if let Ok(arg) = serde_json::from_value::<JsonArgument>(item.clone()) {
                match arg {
                    JsonArgument::Simple(s) => out.push(s),
                    JsonArgument::Conditional { rules, value } => {
                        if check_rules_with_features(&rules, context, features) {
                            match value {
                                JsonArgValue::Single(s) => out.push(s),
                                JsonArgValue::Many(v) => out.extend(v),
                            }
                        }
                    }
                }
            }
        }
    }
}
