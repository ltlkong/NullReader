use super::*;

fn node(id: i64, name: &str) -> Node {
    Node {
        node_id: NodeId::new(id),
        local_name: name.into(),
        ..Default::default()
    }
}

#[test]
fn every_tree_of_a_document_is_queried_and_a_cross_site_frame_looked_in_apart() {
    let mut host = node(2, "div");
    host.shadow_roots = Some(vec![{
        let mut root = node(3, "");
        root.children = Some(vec![{
            let mut frame = node(4, "iframe");
            frame.frame_id = Some(FrameId::new("F"));
            frame
        }]);
        root
    }]);
    let mut local = node(5, "iframe");
    local.frame_id = Some(FrameId::new("L"));
    local.content_document = Some(Box::new(node(6, "")));
    let mut document = node(1, "");
    document.children = Some(vec![host, local]);
    assert_eq!(
        Trees::of(&document),
        Trees {
            roots: [1, 3, 6].map(NodeId::new).to_vec(),
            elsewhere: vec![(FrameId::new("F"), NodeId::new(4))],
        }
    );
}

#[test]
fn a_quad_with_an_area_is_drawn() {
    let quad = Quad::new(vec![10.0, 20.0, 30.0, 20.0, 30.0, 60.0, 10.0, 60.0]);
    assert_eq!(
        drawn(&quad),
        Some(ElementBox {
            x: 20.0,
            y: 40.0,
            width: 20.0,
            height: 40.0
        })
    );
    assert_eq!(drawn(&Quad::new(vec![0.0; 8])), None);
}

/// A document's `DOM` as a test tells it: each command's answer by its method and parameters.
struct Told(fn(&str, &serde_json::Value) -> Result<serde_json::Value>);

#[async_trait::async_trait]
impl Session for Told {
    async fn call<C>(&self, cmd: C) -> Result<C::Response>
    where
        C: chromey::Command + Send + 'static,
        C::Response: Send,
    {
        let params = serde_json::to_value(&cmd)?;
        let answer = (self.0)(&cmd.identifier(), &params)?;
        Ok(C::response_from_value(answer)?)
    }

    async fn main_frame(&self) -> Result<FrameId> {
        Ok(FrameId::new("F"))
    }
}

fn refusal(message: &str) -> Error {
    Error::refused(chromey::types::Error {
        code: -32000,
        message: message.into(),
    })
}

/// A document (node 1) with a shadow root (node 3).
fn document() -> serde_json::Value {
    let node = |id: i64, kind: i64| {
        serde_json::json!({
            "nodeId": id, "backendNodeId": id, "nodeType": kind,
            "nodeName": "", "localName": "", "nodeValue": ""
        })
    };
    let mut host = node(2, 1);
    host["shadowRoots"] = serde_json::json!([node(3, 11)]);
    let mut root = node(1, 9);
    root["children"] = serde_json::json!([host]);
    serde_json::json!({ "root": root })
}

fn node_of(params: &serde_json::Value) -> i64 {
    params["nodeId"].as_i64().unwrap()
}

#[tokio::test]
async fn what_went_away_or_has_no_box_shows_nothing_and_leaves_no_trouble() {
    let dom = Told(|method, params| match method {
        "DOM.getDocument" => Ok(document()),
        "DOM.querySelectorAll" if node_of(params) == 1 => {
            Ok(serde_json::json!({ "nodeIds": [10, 11] }))
        }
        "DOM.querySelectorAll" => Err(refusal("Could not find node with given id")),
        "DOM.getContentQuads" if node_of(params) == 10 => {
            Err(refusal("No node with given id found"))
        }
        _ => Err(refusal("Could not compute content quads.")),
    });
    let mut trouble = None;
    let (found, _) = look_in(&dom, "button", &mut trouble).await.unwrap();
    assert_eq!(found, None);
    assert_eq!(trouble, None);
}

#[tokio::test]
async fn any_other_failure_of_a_look_is_kept_and_the_look_goes_on() {
    let dom = Told(|method, params| match method {
        "DOM.getDocument" => Ok(document()),
        "DOM.querySelectorAll" if node_of(params) == 1 => Ok(serde_json::json!({ "nodeIds": [] })),
        "DOM.querySelectorAll" => Ok(serde_json::json!({ "nodeIds": [10, 11] })),
        "DOM.getContentQuads" if node_of(params) == 10 => Err(refusal("Internal error")),
        _ => Ok(serde_json::json!({ "quads": [[10.0, 20.0, 30.0, 20.0, 30.0, 60.0, 10.0, 60.0]] })),
    });
    let mut trouble = None;
    let (found, _) = look_in(&dom, "button", &mut trouble).await.unwrap();
    assert_eq!(found.map(|b| (b.x, b.y)), Some((20.0, 40.0)));
    assert!(matches!(trouble, Some(Error::Refused { .. })));
}

#[tokio::test]
async fn a_selector_the_document_refuses_is_no_selector() {
    let dom = Told(|method, _| match method {
        "DOM.getDocument" => Ok(document()),
        _ => Err(refusal("DOM Error while querying")),
    });
    let mut trouble = None;
    let refused = look_in(&dom, "[", &mut trouble).await.unwrap_err();
    assert!(matches!(refused, Error::Script(_)), "{refused:?}");
}
