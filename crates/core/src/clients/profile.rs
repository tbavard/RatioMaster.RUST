//! A client profile as described in clients.json.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ClientProfile {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "family")]
    pub family: Option<String>,
    #[serde(rename = "version")]
    pub version: Option<String>,
    #[serde(rename = "httpprotocol")]
    pub http_protocol: String,
    /// Whether percent-escapes of the info hash use upper-case hex digits.
    #[serde(rename = "hashuppercase")]
    pub hash_upper_case: bool,
    #[serde(rename = "keytemplate")]
    pub key_template: String,
    /// Raw header lines, sent in this order; "{host}" is replaced by the tracker host.
    #[serde(rename = "headers")]
    pub headers: String,
    /// Characters besides letters and digits that the client leaves unescaped.
    #[serde(rename = "unreserved")]
    pub unreserved: String,
    /// Whether "{host}" carries the port when it is not the default one; BitComet writes the bare host.
    #[serde(rename = "hostport")]
    pub host_port: bool,
    #[serde(rename = "peeridtemplate")]
    pub peer_id_template: String,
    #[serde(rename = "query")]
    pub query: String,
    #[serde(rename = "defnumwant")]
    pub def_num_want: i32,
    /// Peers asked for once the torrent is complete, when the client asks for fewer (Vuze).
    #[serde(rename = "seedingnumwant")]
    pub seeding_num_want: Option<i32>,
    /// Whether the stopped announce keeps the usual numwant instead of 0 (BitComet 2.x).
    #[serde(rename = "keepnumwantonstop")]
    pub keep_num_want_on_stop: bool,
    /// Whether "&natmapped=1&localip=" is also sent with the started announce.
    #[serde(rename = "localiponstart")]
    pub local_ip_on_start: bool,
    /// Minutes after which the client draws a new key; 0 keeps the same key for the whole run.
    #[serde(rename = "keyrefreshminutes")]
    pub key_refresh_minutes: i32,
    #[serde(rename = "portranges")]
    pub port_ranges: String,
    /// True when the identity can be read from the memory of the running client.
    #[serde(rename = "parse")]
    pub parse: bool,
    #[serde(rename = "searchstring")]
    pub search_string: Option<String>,
    #[serde(rename = "processname")]
    pub process_name: Option<String>,
    #[serde(rename = "startoffset")]
    pub start_offset: i64,
    #[serde(rename = "maxoffset")]
    pub max_offset: i64,
}

impl Default for ClientProfile {
    fn default() -> Self {
        Self {
            name: String::new(),
            family: None,
            version: None,
            http_protocol: "HTTP/1.1".into(),
            hash_upper_case: false,
            key_template: String::new(),
            headers: String::new(),
            unreserved: String::new(),
            host_port: true,
            peer_id_template: String::new(),
            query: String::new(),
            def_num_want: 200,
            seeding_num_want: None,
            keep_num_want_on_stop: false,
            local_ip_on_start: false,
            key_refresh_minutes: 0,
            port_ranges: String::new(),
            parse: false,
            search_string: None,
            process_name: None,
            start_offset: 0,
            max_offset: 0,
        }
    }
}

impl ClientProfile {
    #[must_use]
    pub fn display_version(&self) -> &str {
        self.version.as_deref().unwrap_or("")
    }

    #[must_use]
    pub fn family_name(&self) -> &str {
        self.family.as_deref().unwrap_or(&self.name)
    }
}
