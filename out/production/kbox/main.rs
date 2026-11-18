#[allow(clippy::all)]
pub mod proto {
    tonic::include_proto!("dev.kbox.daemon");
}

fn main() {
    println!("Hello, world!");
}

#[cfg(test)]
mod tests {
    use super::proto::*;

    #[test]
    fn test_proto_structs() {
        let req = CompileRequest {
            compiler: Some(compile_request::Compiler::ReleaseVersion(
                "2.1.0".to_string(),
            )),
            args: vec!["-Xir-produce-js".to_string()],
            cwd: "/tmp".to_string(),
        };

        assert_eq!(req.cwd, "/tmp");
        assert_eq!(req.args, vec!["-Xir-produce-js"]);
    }
}
