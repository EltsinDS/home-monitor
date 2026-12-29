export type Role = "owner" | "viewer" | "files_readonly";
export type CollectorState = "ok" | "partial" | "unavailable" | "disabled";
export type Section =
  | "overview"
  | "hardware"
  | "network"
  | "devices"
  | "containers"
  | "services"
  | "files"
  | "terminal"
  | "alerts"
  | "backups"
  | "settings";
export interface Session {
  required: boolean;
  authenticated: boolean;
  role: Role | null;
  files: boolean;
  keys_configured: boolean;
  session_days: number;
  login_links: boolean;
}
export interface Preferences {
  layout_version?: number;
  revision: number;
  default_section: Section;
  sections: Section[];
  file_start_root: string | null;
  aliases: Record<string, string>;
}
export interface Settings {
  preferences: Preferences;
  editable: boolean;
  management: Management;
  base_path: string;
}
export interface Management {
  terminal: boolean;
  bluetooth: boolean;
  wifi: boolean;
  docker: boolean;
  systemd: string[];
  reboot?: boolean;
  alerts: boolean;
  backups: boolean;
}
export interface Cpu {
  model: string;
  threads: number;
  usage: number | null;
  temperature: number | null;
  load: number[];
  uptime: number | null;
}
export interface Memory {
  total: number;
  used: number;
  available: number;
  usage: number | null;
  temperature: number | null;
  swap_total: number;
  swap_used: number;
  sensors: { name: string; temperature: number }[];
}
export interface Gpu {
  id: string;
  model: string;
  driver?: string;
  usage: number | null;
  temperature: number | null;
}
export interface Filesystem {
  mount: string;
  total: number;
  used: number;
  available: number;
  usage: number | null;
}
export interface Disk {
  id: string;
  model: string | null;
  transport: string | null;
  size: number | null;
  filesystems: Filesystem[];
  temperature: number | null;
  read: number | null;
  write: number | null;
  usage: number | null;
  smart?: {
    passed: boolean | null;
    wear: number | null;
    timestamp: number;
    hours: number | null;
  };
}
export interface Fan {
  id: string;
  sensor: string;
  label: string;
  state: string;
  rpm: number | null;
  pwm: number | null;
}
export interface BoardSensor {
  id: string;
  sensor: string;
  label: string;
  kind: string;
  unit: string;
  value: number | null;
  alarm: boolean | null;
  verified: boolean;
}
export interface Interface {
  id: string;
  kind?: string;
  group?: string;
  state: string | null;
  addresses: string[];
  rx: number | null;
  tx: number | null;
  rx_bytes: number;
  tx_bytes: number;
}
export interface Peer {
  HostName?: string;
  OS?: string;
  Online?: boolean;
  Active?: boolean;
  TailscaleIPs?: string[];
  RxBytes?: number;
  TxBytes?: number;
  ExitNodeOption?: boolean;
  Direct?: boolean;
  Relay?: string;
}
export interface BluetoothAdapter {
  id: string;
  name?: string;
  address?: string;
  powered?: boolean;
  discoverable?: boolean;
  pairable?: boolean;
}
export interface BluetoothDevice {
  name?: string;
  address: string;
  adapter?: string;
  paired?: boolean;
  connected?: boolean;
  trusted?: boolean;
  rssi?: number;
  battery?: number;
}
export interface Container {
  ID: string;
  Names: string;
  Image: string;
  State: string;
  Status: string;
  protected?: boolean;
  Ports?: string;
  CPUPerc?: string;
  MemUsage?: string;
  MemPerc?: string;
  NetIO?: string;
  BlockIO?: string;
}
export interface SystemService {
  unit: string;
  load: string;
  active: string;
  sub: string;
  description: string;
}
export interface DockerNetwork {
  ID: string;
  Name: string;
  Driver: string;
  Scope: string;
}
export interface CustomMetric {
  id: string;
  label: string;
  unit: string;
  value: number | null;
  chart_max: number | null;
  state: string;
}
export interface Snapshot {
  timestamp: number;
  hostname: string;
  kernel: string;
  cpu: Cpu | null;
  memory: Memory | null;
  gpus: Gpu[];
  disks: Disk[];
  fans: Fan[];
  fan_controls: { id: string; sensor: string; pwm: number }[];
  motherboard?: BoardSensor[];
  network: {
    interfaces: Interface[];
    default_route: { device: string; gateway: string } | null;
  } | null;
  tailscale: { state: string; self: Peer; peers: Peer[] } | null;
  containers: Container[] | null;
  docker_networks?: DockerNetwork[] | null;
  services?: SystemService[] | null;
  metrics?: Record<string, number>;
  bluetooth: {
    state: string;
    adapters: BluetoothAdapter[];
    devices: BluetoothDevice[];
  } | null;
  custom_metrics: CustomMetric[];
  collectors: Record<string, { state: CollectorState }>;
  sampling_seconds: number;
  history_days: number;
}
export interface History {
  start: number;
  end: number;
  step: number;
  series: Record<string, [number, number][]>;
  stats?: Record<
    string,
    [min: number, max: number, peak: number, count: number][]
  >;
}
export interface Series {
  key: string;
  label: string;
  color: string;
  scale?: number;
  unit?: string;
}
export interface FileRoot {
  id: string;
  label: string;
  writable: boolean;
}
export interface FileEntry {
  name: string;
  kind: "file" | "directory" | "symlink" | "other";
  size: number | null;
  modified: number | null;
}
export interface FileList {
  path: string;
  entries: FileEntry[];
  writable: boolean;
  truncated: boolean;
}
export interface WifiStatus {
  interface: string;
  status: Record<string, string>;
  profiles: { id: number; ssid: string; flags: string }[];
}
export interface WifiNetwork {
  ssid: string;
  bssid: string;
  frequency: number | null;
  signal: number | null;
  security: string | null;
}
export interface ManagementReply<T = unknown> {
  ok: boolean;
  code: string;
  data: T;
}
export type T = (key: string) => string;
export type Rename = (key: string, label: string) => void;
export type Navigate = (section: Section) => void;
export interface AlertRule {
  id: string;
  metric: string;
  enabled: boolean;
  below: boolean;
  threshold: number;
  duration_seconds: number;
  hysteresis: number;
}
export type WebhookFormat = "json" | "discord" | "slack" | "ntfy";
export interface AlertSettings {
  revision: number;
  enabled: boolean;
  rules: AlertRule[];
  telegram: {
    enabled: boolean;
    chat_id: string;
    message_thread_id: number | null;
    token_configured: boolean;
  };
  webhook: { enabled: boolean; format: WebhookFormat; url_configured: boolean };
}
export interface AlertEvent {
  timestamp: number;
  rule: string;
  metric: string;
  value: number;
  threshold: number;
  active: boolean;
}
export interface AlertStatus {
  settings: AlertSettings;
  active: { rule: string; metric: string; since: number; value: number }[];
  events: AlertEvent[];
  last_delivery: string | null;
  available: boolean;
}
export interface BackupPreferences {
  revision: number;
  enabled: boolean;
  interval_hours: number;
  retain: number;
  roots: string[];
}
export interface Archive {
  root: string;
  name: string;
  timestamp: number;
  size: number;
}
export interface Replication {
  provider: "yandex" | "google-drive" | "s3" | "sftp" | "webdav" | "dropbox";
  state: "verified" | "failed" | "pending" | "unavailable" | "stale";
  checked?: number;
  success?: number | null;
  pending?: number;
  verified?: number;
}
export interface BackupStatus {
  replication?: Replication[];
  available: boolean;
  roots: { id: string; label: string }[];
  preferences: BackupPreferences;
  archives: Archive[];
  used_bytes: number;
  max_total_bytes: number;
  max_archive_bytes: number;
  running: string | null;
  last_result: string | null;
}
