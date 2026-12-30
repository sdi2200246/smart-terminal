use crate::core::ModelName;

pub fn to_nvidia_model_string(model: ModelName) -> String {
    match model {
        ModelName::Nemotron3_5SuperVlFree => "nvidia/nemotron-3.5-super-vl-120b-a12b".into(),
        _ => "nvidia/nemotron-3.5-super-vl-120b-a12b".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_model_names_to_nvidia_slugs() {
        assert_eq!(
            to_nvidia_model_string(ModelName::Nemotron3_5SuperVlFree),
            "nvidia/nemotron-3.5-super-vl-120b-a12b"
        );
        assert_eq!(
            to_nvidia_model_string(ModelName::GptOss120B),
            "nvidia/nemotron-3.5-super-vl-120b-a12b"
        );
    }
}
