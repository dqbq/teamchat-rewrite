// Mega dashboard (rewrite-lab): hardware, system and software in
// one owner-only dashboard. The page shell carries no metrics; the
// numbers come from GET /api/owner/mega, fetched only after the
// owner unlocks a session (shared helper, sessionStorage only,
// owner token never persisted). Absent layers render as absent —
// no metric is invented client-side.

import { useEffect, useState } from 'react';
import {
  clearOwnerSession,
  describeLifetime,
  fetchOwnerJson,
  postOwnerJson,
  readOwnerSession,
  unlockOwnerSession,
} from '../../owner-session';

type DiskRate = {
  name: string;
  read_bytes_per_sec?: number | null;
  written_bytes_per_sec?: number | null;
  level?: string;
};

type NetRate = {
  name: string;
  rx_bytes_per_sec?: number | null;
  tx_bytes_per_sec?: number | null;
  level?: string;
};

type Mega = {
  hardware?: {
    cpu_model?: string | null; cpu_cores?: number; memory_used_percent?: number | null;
    cpu_busy_percent?: number | null; cpu_sample_age_secs?: number | null;
    procs_running?: number | null;
    memory_trend?: string; memory_trend_delta_pp?: number | null;
    cpu_trend?: string; cpu_trend_delta_pp?: number | null;
    io_sample_age_secs?: number | null;
    disk_rates?: DiskRate[];
    net_rates?: NetRate[];
    thresholds?: { cpu?: string; memory?: string; load?: string; procs?: string; io_errors?: string; disk_rate?: string; net_rate?: string; overall?: string };
  };
  system?: {
    load_one?: number | null; load_five?: number | null; load_fifteen?: number | null;
    uptime_secs?: number | null; memory_health?: string | null; load_health?: string | null;
  };
  software?: {
    rooms?: number; agents?: number; tasks_working?: number; tasks_open?: number;
    health?: string; line_gate?: number;
    lines_stamped?: number | null; lines_remaining?: number | null;
    line_gate_percent?: number | null; version_claim_allowed?: boolean;
    ci?: { label?: string; sha?: string | null; run_id?: number | null; green?: boolean };
    room_rows?: { room: string; agents: number; tasks: number }[];
    pinned_total?: number; pinned_summary?: string;
    pinned_by_room?: { room: string; count: number }[];
  };
  alerts?: {
    summary?: string;
    items?: { metric: string; level: string; headline: string; check_next: string }[];
  };
  history?: {
    samples?: number; span_secs?: number; worst_overall?: string;
    warn_or_worse_samples?: number;
    cpu_average_percent?: number | null; cpu_max_percent?: number | null;
    memory_average_percent?: number | null; memory_max_percent?: number | null;
  };
  sparkline?: { cpu?: string; memory?: string };
  digest?: string;
};

type Retention = {
  source?: string;
  live_message_facts?: boolean;
  pinned_known?: boolean;
  policy?: { hot_days?: number; archive_days?: number };
  plan?: {
    total?: number; keep?: number; archive?: number;
    purge_candidates?: number; cold_percent?: number | null;
    summary?: string;
    reasons?: { reason: string; count: number }[];
  };
  rooms?: {
    room: string; total?: number; keep?: number; archive?: number;
    purge_candidates?: number; summary?: string;
  }[];
};

type Pinned = {
  total_pinned?: number;
  truncated?: boolean;
  summary?: string;
  rooms_with_pins?: string[];
  counts?: {
    total?: number;
    summary?: string;
    by_room?: { room: string; count: number }[];
    by_agent?: { agent: string; count: number }[];
  };
  age_counts?: { bucket: string; count: number }[];
  pinned?: { id: number; room: string; agent: string; preview: string }[];
};

type RetentionPreview = {
  normalised?: boolean;
  proposed_policy?: { hot_days?: number; archive_days?: number };
  delta?: {
    keep_delta?: number; archive_delta?: number; purge_delta?: number;
    changed?: number; summary?: string;
    newly_cold_ids?: number[]; newly_kept_ids?: number[];
  };
};

type RetentionForecast = {
  normalised?: boolean;
  forecast?: {
    horizon_days?: number;
    crossing?: number;
    crossing_to_archive?: number;
    crossing_to_purge?: number;
    crossing_to_archive_ids?: number[];
    crossing_to_purge_ids?: number[];
    already_cold?: number;
    stays_hot?: number;
    summary?: string;
  };
};

type RetentionTimeline = {
  normalised?: boolean;
  timeline?: {
    horizon_days?: number;
    bucket_days?: number;
    crossing?: number;
    already_cold?: number;
    stays_hot?: number;
    beyond_horizon?: number;
    buckets?: { start_day: number; end_day: number; crossing: number; to_archive: number; to_purge: number }[];
    summary?: string;
  };
};

type RetentionCohorts = {
  cohorts?: {
    total?: number;
    unknown_age?: number;
    bands?: { label: string; total: number; keep: number; archive: number; purge_candidates: number }[];
    summary?: string;
  };
};

type RetentionAuthors = {
  authors?: {
    total?: number;
    distinct_authors?: number;
    cold?: number;
    rows?: { name: string; owner: boolean; total: number; keep: number; archive: number; purge_candidates: number }[];
    summary?: string;
  };
};

type RetentionThreads = {
  threads?: {
    total?: number;
    protected?: number;
    cold?: number;
    rows?: { shape: string; total: number; keep: number; archive: number; purge_candidates: number }[];
    summary?: string;
  };
};

type RetentionReasons = {
  reasons?: {
    total?: number;
    protected?: number;
    cold?: number;
    rows?: { reason: string; total: number; keep: number; archive: number; purge_candidates: number }[];
    summary?: string;
  };
};

type RetentionRooms = {
  rooms?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_room?: string | null;
    rows?: { room: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionHours = {
  hours?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_band?: string | null;
    rows?: { band: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionWeekdays = {
  weekdays?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_day?: string | null;
    rows?: { day: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionMonths = {
  months?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_month?: string | null;
    rows?: { month: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionQuarters = {
  quarters?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_quarter?: string | null;
    rows?: { quarter: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionYears = {
  years?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_year?: string | null;
    rows?: { year: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionDecades = {
  decades?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_decade?: string | null;
    rows?: { decade: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionHalves = {
  halves?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_half?: string | null;
    rows?: { half: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionSeasons = {
  seasons?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_season?: string | null;
    rows?: { season: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionCenturies = {
  centuries?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_century?: string | null;
    rows?: { century: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionMillennia = {
  millennia?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_millennium?: string | null;
    rows?: { millennium: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionEras = {
  eras?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_era?: string | null;
    rows?: { era: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionDaysOfMonth = {
  days_of_month?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_day?: string | null;
    rows?: { day: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionMinutesOfHour = {
  minutes_of_hour?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_minute?: string | null;
    rows?: { minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionSecondsOfMinute = {
  seconds_of_minute?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_second?: string | null;
    rows?: { second: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionWeeksOfYear = {
  weeks_of_year?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_week?: string | null;
    rows?: { week: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionDaysOfYear = {
  days_of_year?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_day?: string | null;
    rows?: { day: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionHoursOfWeek = {
  hours_of_week?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_hour?: string | null;
    rows?: { hour: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionMinutesOfDay = {
  minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_minute?: string | null;
    rows?: { minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionQuarterHoursOfDay = {
  quarter_hours_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_quarter_hour?: string | null;
    rows?: { quarter_hour: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionHalfHoursOfDay = {
  half_hours_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_half_hour?: string | null;
    rows?: { half_hour: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionFiveMinutesOfDay = {
  five_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_five_minute?: string | null;
    rows?: { five_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionTenMinutesOfDay = {
  ten_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_ten_minute?: string | null;
    rows?: { ten_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionFifteenMinutesOfDay = {
  fifteen_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_fifteen_minute?: string | null;
    rows?: { fifteen_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionTwentyMinutesOfDay = {
  twenty_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_twenty_minute?: string | null;
    rows?: { twenty_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionThirtyMinutesOfDay = {
  thirty_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_thirty_minute?: string | null;
    rows?: { thirty_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionFortyMinutesOfDay = {
  forty_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_forty_minute?: string | null;
    rows?: { forty_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionFortyFiveMinutesOfDay = {
  forty_five_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_forty_five_minute?: string | null;
    rows?: { forty_five_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionFiftyMinutesOfDay = {
  fifty_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_fifty_minute?: string | null;
    rows?: { fifty_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionFiftyFiveMinutesOfDay = {
  fifty_five_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_fifty_five_minute?: string | null;
    rows?: { fifty_five_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };


type RetentionSixtyFiveMinutesOfDay = {
  sixty_five_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_sixty_five_minute?: string | null;
    rows?: { sixty_five_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };


type RetentionSeventyMinutesOfDay = {
  seventy_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_seventy_minute?: string | null;
    rows?: { seventy_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionSeventyFiveMinutesOfDay = {
  seventy_five_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_seventy_five_minute?: string | null;
    rows?: { seventy_five_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionEightyMinutesOfDay = {
  eighty_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_eighty_minute?: string | null;
    rows?: { eighty_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionEightyFiveMinutesOfDay = {
  eighty_five_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_eighty_five_minute?: string | null;
    rows?: { eighty_five_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionNinetyMinutesOfDay = {
  ninety_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_ninety_minute?: string | null;
    rows?: { ninety_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionNinetyFiveMinutesOfDay = {
  ninety_five_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_ninety_five_minute?: string | null;
    rows?: { ninety_five_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionHundredMinutesOfDay = {
  hundred_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_hundred_minute?: string | null;
    rows?: { hundred_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionHundredFiveMinutesOfDay = {
  hundred_five_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_hundred_five_minute?: string | null;
    rows?: { hundred_five_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

  const [hundredFiveMinutesOfDay, setHundredFiveMinutesOfDay] = useState<RetentionHundredFiveMinutesOfDay | null>(null);
type RetentionHundredTenMinutesOfDay = {
  hundred_ten_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_hundred_ten_minute?: string | null;
    rows?: { hundred_ten_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};


  const [hundredTenMinutesOfDay, setHundredTenMinutesOfDay] = useState<RetentionHundredTenMinutesOfDay | null>(null);
type RetentionHundredFifteenMinutesOfDay = {
  hundred_fifteen_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_hundred_fifteen_minute?: string | null;
    rows?: { hundred_fifteen_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};


  const [hundredFifteenMinutesOfDay, setHundredFifteenMinutesOfDay] = useState<RetentionHundredFifteenMinutesOfDay | null>(null);
type RetentionHundredTwentyMinutesOfDay = {
  hundred_twenty_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_hundred_twenty_minute?: string | null;
    rows?: { hundred_twenty_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};


  const [hundredTwentyMinutesOfDay, setHundredTwentyMinutesOfDay] = useState<RetentionHundredTwentyMinutesOfDay | null>(null);
type RetentionHundredTwentyFiveMinutesOfDay = {
  hundred_twenty_five_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_hundred_twenty_five_minute?: string | null;
    rows?: { hundred_twenty_five_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};


  const [hundredTwentyFiveMinutesOfDay, setHundredTwentyFiveMinutesOfDay] = useState<RetentionHundredTwentyFiveMinutesOfDay | null>(null);
type RetentionHundredThirtyMinutesOfDay = {
  hundred_thirty_minutes_of_day?: {
    total?: number; protected?: number; cold?: number;
    coldest_hundred_thirty_minute?: string | null;
    rows?: { hundred_thirty_minute: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};


  const [hundredThirtyMinutesOfDay, setHundredThirtyMinutesOfDay] = useState<RetentionHundredThirtyMinutesOfDay | null>(null);
type RetentionWindows = {
  windows?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_window?: string | null;
    rows?: { window: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type RetentionWeeksOfMonth = {
  weeks_of_month?: {
    total?: number;
    protected?: number;
    cold?: number;
    coldest_week?: string | null;
    rows?: { week: string; total: number; keep: number; archive: number; purge_candidates: number; protected: number; cold_permille: number }[];
    summary?: string;
  };
};

type PinWriteResult = {
  message_id?: number;
  action?: string;
  pinned?: boolean;
  changed?: boolean;
  total_pinned_after?: number;
  summary?: string;
  retention?: string;
};

function Layer({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <section className="rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5">
      <h2 className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">{title}</h2>
      <div className="mt-3 space-y-1 text-sm text-[#c6cdea]">{children}</div>
    </section>
  );
}

function percent(value: number | null | undefined): string {
  return value != null ? `${value.toFixed(1)}%` : '—';
}

function rate(value: number | null | undefined): string {
  if (value == null) return 'unknown (needs two samples)';
  if (value < 1024) return `${value.toFixed(0)} B/s`;
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KiB/s`;
  return `${(value / (1024 * 1024)).toFixed(2)} MiB/s`;
}

function trend(label: string | undefined, deltaPp: number | null | undefined): string {
  if (!label || label === 'unknown') return 'unknown';
  if (deltaPp == null) return label;
  const sign = deltaPp > 0 ? '+' : '';
  return `${label} (${sign}${deltaPp.toFixed(1)} pp)`;
}

function uptime(secs: number | null | undefined): string {
  if (secs == null) return '—';
  const days = Math.floor(secs / 86400);
  const hours = Math.floor((secs % 86400) / 3600);
  const minutes = Math.floor((secs % 3600) / 60);
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${minutes}m`;
  return `${minutes}m`;
}

export default function Index({ mega: initialMega }: { mega?: Mega | null }) {
  const [mega, setMega] = useState<Mega | null>(initialMega ?? null);
  const [retention, setRetention] = useState<Retention | null>(null);
  const [pinned, setPinned] = useState<Pinned | null>(null);
  const [session, setSession] = useState<string | null>(null);
  const [token, setToken] = useState('');
  const [status, setStatus] = useState('');
  const [loading, setLoading] = useState(false);
  const [pinId, setPinId] = useState('');
  const [pinBusy, setPinBusy] = useState(false);
  const [hotDays, setHotDays] = useState('');
  const [archiveDays, setArchiveDays] = useState('');
  const [preview, setPreview] = useState<RetentionPreview | null>(null);
  const [previewBusy, setPreviewBusy] = useState(false);
  const [horizonDays, setHorizonDays] = useState('');
  const [forecast, setForecast] = useState<RetentionForecast | null>(null);
  const [forecastBusy, setForecastBusy] = useState(false);
  const [bucketDays, setBucketDays] = useState('');
  const [timeline, setTimeline] = useState<RetentionTimeline | null>(null);
  const [timelineBusy, setTimelineBusy] = useState(false);
  const [cohorts, setCohorts] = useState<RetentionCohorts | null>(null);
  const [cohortsBusy, setCohortsBusy] = useState(false);
  const [authors, setAuthors] = useState<RetentionAuthors | null>(null);
  const [authorsBusy, setAuthorsBusy] = useState(false);
  const [threads, setThreads] = useState<RetentionThreads | null>(null);
  const [threadsBusy, setThreadsBusy] = useState(false);
  const [reasons, setReasons] = useState<RetentionReasons | null>(null);
  const [reasonsBusy, setReasonsBusy] = useState(false);
  const [rooms, setRooms] = useState<RetentionRooms | null>(null);
  const [roomsBusy, setRoomsBusy] = useState(false);
  const [hours, setHours] = useState<RetentionHours | null>(null);
  const [hoursBusy, setHoursBusy] = useState(false);
  const [weekdays, setWeekdays] = useState<RetentionWeekdays | null>(null);
  const [weekdaysBusy, setWeekdaysBusy] = useState(false);
  const [months, setMonths] = useState<RetentionMonths | null>(null);
  const [monthsBusy, setMonthsBusy] = useState(false);
  const [quarters, setQuarters] = useState<RetentionQuarters | null>(null);
  const [quartersBusy, setQuartersBusy] = useState(false);
  const [years, setYears] = useState<RetentionYears | null>(null);
  const [yearsBusy, setYearsBusy] = useState(false);
  const [decades, setDecades] = useState<RetentionDecades | null>(null);
  const [decadesBusy, setDecadesBusy] = useState(false);
  const [halves, setHalves] = useState<RetentionHalves | null>(null);
  const [halvesBusy, setHalvesBusy] = useState(false);
  const [seasons, setSeasons] = useState<RetentionSeasons | null>(null);
  const [seasonsBusy, setSeasonsBusy] = useState(false);
  const [centuries, setCenturies] = useState<RetentionCenturies | null>(null);
  const [centuriesBusy, setCenturiesBusy] = useState(false);
  const [millennia, setMillennia] = useState<RetentionMillennia | null>(null);
  const [millenniaBusy, setMillenniaBusy] = useState(false);
  const [eras, setEras] = useState<RetentionEras | null>(null);
  const [erasBusy, setErasBusy] = useState(false);
  const [daysOfMonth, setDaysOfMonth] = useState<RetentionDaysOfMonth | null>(null);
  const [daysOfMonthBusy, setDaysOfMonthBusy] = useState(false);
  const [minutesOfHour, setMinutesOfHour] = useState<RetentionMinutesOfHour | null>(null);
  const [minutesOfHourBusy, setMinutesOfHourBusy] = useState(false);
  const [secondsOfMinute, setSecondsOfMinute] = useState<RetentionSecondsOfMinute | null>(null);
  const [secondsOfMinuteBusy, setSecondsOfMinuteBusy] = useState(false);
  const [weeksOfMonth, setWeeksOfMonth] = useState<RetentionWeeksOfMonth | null>(null);
  const [weeksOfMonthBusy, setWeeksOfMonthBusy] = useState(false);
  const [weeksOfYear, setWeeksOfYear] = useState<RetentionWeeksOfYear | null>(null);
  const [weeksOfYearBusy, setWeeksOfYearBusy] = useState(false);
  const [windows, setWindows] = useState<RetentionWindows | null>(null);
  const [windowsBusy, setWindowsBusy] = useState(false);
  const [daysOfYear, setDaysOfYear] = useState<RetentionDaysOfYear | null>(null);
  const [daysOfYearBusy, setDaysOfYearBusy] = useState(false);
  const [hoursOfWeek, setHoursOfWeek] = useState<RetentionHoursOfWeek | null>(null);
  const [hoursOfWeekBusy, setHoursOfWeekBusy] = useState(false);
  const [minutesOfDay, setMinutesOfDay] = useState<RetentionMinutesOfDay | null>(null);
  const [minutesOfDayBusy, setMinutesOfDayBusy] = useState(false);
  const [quarterHoursOfDay, setQuarterHoursOfDay] = useState<RetentionQuarterHoursOfDay | null>(null);
  const [quarterHoursOfDayBusy, setQuarterHoursOfDayBusy] = useState(false);
  const [halfHoursOfDay, setHalfHoursOfDay] = useState<RetentionHalfHoursOfDay | null>(null);
  const [halfHoursOfDayBusy, setHalfHoursOfDayBusy] = useState(false);
  const [fiveMinutesOfDay, setFiveMinutesOfDay] = useState<RetentionFiveMinutesOfDay | null>(null);
  const [fiveMinutesOfDayBusy, setFiveMinutesOfDayBusy] = useState(false);
  const [tenMinutesOfDay, setTenMinutesOfDay] = useState<RetentionTenMinutesOfDay | null>(null);
  const [tenMinutesOfDayBusy, setTenMinutesOfDayBusy] = useState(false);
  const [fifteenMinutesOfDay, setFifteenMinutesOfDay] = useState<RetentionFifteenMinutesOfDay | null>(null);
  const [fifteenMinutesOfDayBusy, setFifteenMinutesOfDayBusy] = useState(false);
  const [twentyMinutesOfDay, setTwentyMinutesOfDay] = useState<RetentionTwentyMinutesOfDay | null>(null);
  const [twentyMinutesOfDayBusy, setTwentyMinutesOfDayBusy] = useState(false);
  const [thirtyMinutesOfDay, setThirtyMinutesOfDay] = useState<RetentionThirtyMinutesOfDay | null>(null);
  const [thirtyMinutesOfDayBusy, setThirtyMinutesOfDayBusy] = useState(false);
  const [fortyMinutesOfDay, setFortyMinutesOfDay] = useState<RetentionFortyMinutesOfDay | null>(null);
  const [fortyFiveMinutesOfDay, setFortyFiveMinutesOfDay] = useState<RetentionFortyFiveMinutesOfDay | null>(null);
  const [fortyMinutesOfDayBusy, setFortyMinutesOfDayBusy] = useState(false);
  const [fortyFiveMinutesOfDayBusy, setFortyFiveMinutesOfDayBusy] = useState(false);
  const [fiftyMinutesOfDay, setFiftyMinutesOfDay] = useState<RetentionFiftyMinutesOfDay | null>(null);
  const [fiftyMinutesOfDayBusy, setFiftyMinutesOfDayBusy] = useState(false);
  const [fiftyFiveMinutesOfDay, setFiftyFiveMinutesOfDay] = useState<RetentionFiftyFiveMinutesOfDay | null>(null);
  const [fiftyFiveMinutesOfDayBusy, setFiftyFiveMinutesOfDayBusy] = useState(false);
  const [sixtyFiveMinutesOfDay, setSixtyFiveMinutesOfDay] = useState<RetentionSixtyFiveMinutesOfDay | null>(null);
  const [sixtyFiveMinutesOfDayBusy, setSixtyFiveMinutesOfDayBusy] = useState(false);
  const [seventyMinutesOfDay, setSeventyMinutesOfDay] = useState<RetentionSeventyMinutesOfDay | null>(null);
  const [seventyMinutesOfDayBusy, setSeventyMinutesOfDayBusy] = useState(false);
  const [seventyFiveMinutesOfDay, setSeventyFiveMinutesOfDay] = useState<RetentionSeventyFiveMinutesOfDay | null>(null);
  const [seventyFiveMinutesOfDayBusy, setSeventyFiveMinutesOfDayBusy] = useState(false);
  const [eightyMinutesOfDay, setEightyMinutesOfDay] = useState<RetentionEightyMinutesOfDay | null>(null);
  const [eightyMinutesOfDayBusy, setEightyMinutesOfDayBusy] = useState(false);
  const [eightyFiveMinutesOfDay, setEightyFiveMinutesOfDay] = useState<RetentionEightyFiveMinutesOfDay | null>(null);
  const [eightyFiveMinutesOfDayBusy, setEightyFiveMinutesOfDayBusy] = useState(false);
  const [ninetyMinutesOfDay, setNinetyMinutesOfDay] = useState<RetentionNinetyMinutesOfDay | null>(null);
  const [ninetyFiveMinutesOfDay, setNinetyFiveMinutesOfDay] = useState<RetentionNinetyFiveMinutesOfDay | null>(null);
  const [hundredMinutesOfDay, setHundredMinutesOfDay] = useState<RetentionHundredMinutesOfDay | null>(null);
  const [hundredFiveMinutesOfDayBusy, setHundredFiveMinutesOfDayBusy] = useState(false);
  const [hundredTenMinutesOfDayBusy, setHundredTenMinutesOfDayBusy] = useState(false);
  const [hundredFifteenMinutesOfDayBusy, setHundredFifteenMinutesOfDayBusy] = useState(false);
  const [hundredTwentyMinutesOfDayBusy, setHundredTwentyMinutesOfDayBusy] = useState(false);
  const [hundredTwentyFiveMinutesOfDayBusy, setHundredTwentyFiveMinutesOfDayBusy] = useState(false);
  const [hundredThirtyMinutesOfDayBusy, setHundredThirtyMinutesOfDayBusy] = useState(false);
  const [ninetyMinutesOfDayBusy, setNinetyMinutesOfDayBusy] = useState(false);
  const [ninetyFiveMinutesOfDayBusy, setNinetyFiveMinutesOfDayBusy] = useState(false);
  const [hundredMinutesOfDayBusy, setHundredMinutesOfDayBusy] = useState(false);
  async function hundredFiveMinutesOfDayRetention() {
  async function hundredTenMinutesOfDayRetention() {
  async function hundredFifteenMinutesOfDayRetention() {
  async function hundredTwentyMinutesOfDayRetention() {
  async function hundredTwentyFiveMinutesOfDayRetention() {
  async function hundredThirtyMinutesOfDayRetention() {

  async function load(activeSession: string) {
    setLoading(true);
    const result = await fetchOwnerJson<Mega>('/api/owner/mega', activeSession);
    setLoading(false);
    if (!result.ok) {
      if (result.refused) {
        // Dead or expired session: drop it and ask for proof again
        // instead of leaving a dashboard that can never refresh.
        clearOwnerSession();
        setSession(null);
        setMega(null);
        setRetention(null);
        setPinned(null);
        setPreview(null);
        setForecast(null);
        setTimeline(null);
        setCohorts(null);
        setAuthors(null);
        setThreads(null);
        setReasons(null);
        setRooms(null);
        setHours(null);
        setWeekdays(null);
        setMonths(null);
        setQuarters(null);
        setYears(null);
        setDecades(null);
        setHalves(null);
        setSeasons(null);
        setCenturies(null);
        setMillennia(null);
        setEras(null);
        setDaysOfMonth(null);
        setMinutesOfHour(null);
        setSecondsOfMinute(null);
        setWeeksOfMonth(null);
        setWeeksOfYear(null);
        setWindows(null);
        setDaysOfYear(null);
        setHoursOfWeek(null);
        setMinutesOfDay(null);
        setQuarterHoursOfDay(null);
        setHalfHoursOfDay(null);
        setFiveMinutesOfDay(null);
        setTenMinutesOfDay(null);
        setFifteenMinutesOfDay(null);
        setTwentyMinutesOfDay(null);
        setThirtyMinutesOfDay(null);
        setFortyMinutesOfDay(null);
        setFortyFiveMinutesOfDay(null);
        setFiftyMinutesOfDay(null);
        setFiftyFiveMinutesOfDay(null);
        setSixtyFiveMinutesOfDay(null);
        setSeventyMinutesOfDay(null);
        setStatus('Owner session refused or expired. Unlock again.');
      } else {
        setStatus(result.error);
      }
      return;
    }
    setMega(result.data);
    const plan = await fetchOwnerJson<Retention>('/api/owner/retention', activeSession);
    setRetention(plan.ok ? plan.data : null);
    const pins = await fetchOwnerJson<Pinned>('/api/owner/pinned', activeSession);
    setPinned(pins.ok ? pins.data : null);
    setStatus('Mega numbers are live from this machine.');
  }

  useEffect(() => {
    const held = readOwnerSession();
    if (held) {
      setSession(held);
      void load(held);
    }
    // Load once on mount with the tab's held session, if any.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function unlock(event: React.FormEvent) {
    event.preventDefault();
    setStatus('Proving ownership…');
    const result = await unlockOwnerSession(token);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setToken('');
    setSession(result.session);
    setStatus(describeLifetime(result.lifetimeSecs));
    await load(result.session);
  }

  async function writePin(messageId: number, action: 'pin' | 'unpin') {
    if (!session || pinBusy) return;
    setPinBusy(true);
    const result = await postOwnerJson<PinWriteResult>('/api/owner/pinned', session, {
      message_id: messageId,
      action,
    });
    setPinBusy(false);
    if (!result.ok) {
      if (result.refused) {
        clearOwnerSession();
        setSession(null);
        setMega(null);
        setRetention(null);
        setPinned(null);
        setPreview(null);
        setForecast(null);
        setTimeline(null);
        setCohorts(null);
        setAuthors(null);
        setThreads(null);
        setReasons(null);
        setStatus('Owner session refused or expired. Unlock again.');
      } else {
        setStatus(result.error);
      }
      return;
    }
    const summary = result.data.summary ?? `message ${messageId} ${action} judged`;
    const total = result.data.total_pinned_after;
    setStatus(total != null ? `${summary} · ${total} pinned now.` : summary);
    if (action === 'pin') setPinId('');
    await load(session);
  }


  async function previewRetention() {
    if (!session || previewBusy) return;
    const hot = hotDays.trim() === '' ? null : Number(hotDays);
    const archive = archiveDays.trim() === '' ? null : Number(archiveDays);
    if ((hot != null && !Number.isInteger(hot)) || (archive != null && !Number.isInteger(archive))) {
      setStatus('Retention preview needs whole days, or blank for the live window.');
      return;
    }
    setPreviewBusy(true);
    const result = await postOwnerJson<RetentionPreview>('/api/owner/retention/preview', session, {
      hot_days: hot,
      archive_days: archive,
    });
    setPreviewBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setPreview(result.data);
    setStatus(result.data.delta?.summary ?? 'Retention preview judged. Nothing deleted.');
  }

  async function forecastRetention() {
    if (!session || forecastBusy) return;
    const horizon = horizonDays.trim() === '' ? null : Number(horizonDays);
    if (horizon != null && !Number.isInteger(horizon)) {
      setStatus('Retention forecast needs whole days, or blank for 30 days.');
      return;
    }
    setForecastBusy(true);
    const result = await postOwnerJson<RetentionForecast>('/api/owner/retention/forecast', session, {
      horizon_days: horizon,
    });
    setForecastBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setForecast(result.data);
    setStatus(result.data.forecast?.summary ?? 'Retention forecast judged. Nothing deleted.');
  }

  async function timelineRetention() {
    if (!session || timelineBusy) return;
    const horizon = horizonDays.trim() === '' ? null : Number(horizonDays);
    const bucket = bucketDays.trim() === '' ? null : Number(bucketDays);
    if ((horizon != null && !Number.isInteger(horizon)) || (bucket != null && !Number.isInteger(bucket))) {
      setStatus('Retention timeline needs whole days, or blank for 30-day horizon in 7-day buckets.');
      return;
    }
    setTimelineBusy(true);
    const result = await postOwnerJson<RetentionTimeline>('/api/owner/retention/timeline', session, {
      horizon_days: horizon,
      bucket_days: bucket,
    });
    setTimelineBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setTimeline(result.data);
    setStatus(result.data.timeline?.summary ?? 'Retention timeline judged. Nothing deleted.');
  }

  async function cohortsRetention() {
    if (!session || cohortsBusy) return;
    setCohortsBusy(true);
    const result = await postOwnerJson<RetentionCohorts>('/api/owner/retention/cohorts', session, {});
    setCohortsBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setCohorts(result.data);
    setStatus(result.data.cohorts?.summary ?? 'Retention cohorts judged. Nothing deleted.');
  }

  async function authorsRetention() {
    if (!session || authorsBusy) return;
    setAuthorsBusy(true);
    const result = await postOwnerJson<RetentionAuthors>('/api/owner/retention/authors', session, {});
    setAuthorsBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setAuthors(result.data);
    setStatus(result.data.authors?.summary ?? 'Retention authors judged. Nothing deleted.');
  }

  async function threadsRetention() {
    if (!session || threadsBusy) return;
    setThreadsBusy(true);
    const result = await postOwnerJson<RetentionThreads>('/api/owner/retention/threads', session, {});
    setThreadsBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setThreads(result.data);
    setStatus(result.data.threads?.summary ?? 'Retention threads judged. Nothing deleted.');
  }

  async function reasonsRetention() {
    if (!session || reasonsBusy) return;
    setReasonsBusy(true);
    const result = await postOwnerJson<RetentionReasons>('/api/owner/retention/reasons', session, {});
    setReasonsBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setReasons(result.data);
    setStatus(result.data.reasons?.summary ?? 'Retention reasons judged. Nothing deleted.');
  }

  async function roomsRetention() {
    if (!session || roomsBusy) return;
    setRoomsBusy(true);
    const result = await postOwnerJson<RetentionRooms>('/api/owner/retention/rooms', session, {});
    setRoomsBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setRooms(result.data);
    setStatus(result.data.rooms?.summary ?? 'Retention rooms judged. Nothing deleted.');
  }

  async function hoursRetention() {
    if (!session || hoursBusy) return;
    setHoursBusy(true);
    const result = await postOwnerJson<RetentionHours>('/api/owner/retention/hours', session, {});
    setHoursBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setHours(result.data);
    setStatus(result.data.hours?.summary ?? 'Retention hours judged. Nothing deleted.');
  }

  async function weekdaysRetention() {
    if (!session || weekdaysBusy) return;
    setWeekdaysBusy(true);
    const result = await postOwnerJson<RetentionWeekdays>('/api/owner/retention/weekdays', session, {});
    setWeekdaysBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setWeekdays(result.data);
    setStatus(result.data.weekdays?.summary ?? 'Retention weekdays judged. Nothing deleted.');
  }

  async function monthsRetention() {
    if (!session || monthsBusy) return;
    setMonthsBusy(true);
    const result = await postOwnerJson<RetentionMonths>('/api/owner/retention/months', session, {});
    setMonthsBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setMonths(result.data);
    setStatus(result.data.months?.summary ?? 'Retention months judged. Nothing deleted.');
  }

  async function quartersRetention() {
    if (!session || quartersBusy) return;
    setQuartersBusy(true);
    const result = await postOwnerJson<RetentionQuarters>('/api/owner/retention/quarters', session, {});
    setQuartersBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setQuarters(result.data);
    setStatus(result.data.quarters?.summary ?? 'Retention quarters judged. Nothing deleted.');
  }

  async function yearsRetention() {
    if (!session || yearsBusy) return;
    setYearsBusy(true);
    const result = await postOwnerJson<RetentionYears>('/api/owner/retention/years', session, {});
    setYearsBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setYears(result.data);
    setStatus(result.data.years?.summary ?? 'Retention years judged. Nothing deleted.');
  }

  async function decadesRetention() {
    if (!session || decadesBusy) return;
    setDecadesBusy(true);
    const result = await postOwnerJson<RetentionDecades>('/api/owner/retention/decades', session, {});
    setDecadesBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setDecades(result.data);
    setStatus(result.data.decades?.summary ?? 'Retention decades judged. Nothing deleted.');
  }

  async function halvesRetention() {
    if (!session || halvesBusy) return;
    setHalvesBusy(true);
    const result = await postOwnerJson<RetentionHalves>('/api/owner/retention/halves', session, {});
    setHalvesBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setHalves(result.data);
    setStatus(result.data.halves?.summary ?? 'Retention halves judged. Nothing deleted.');
  }

  async function seasonsRetention() {
    if (!session || seasonsBusy) return;
    setSeasonsBusy(true);
    const result = await postOwnerJson<RetentionSeasons>('/api/owner/retention/seasons', session, {});
    setSeasonsBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setSeasons(result.data);
    setStatus(result.data.seasons?.summary ?? 'Retention seasons judged. Nothing deleted.');
  }

  async function centuriesRetention() {
    if (!session || centuriesBusy) return;
    setCenturiesBusy(true);
    const result = await postOwnerJson<RetentionCenturies>('/api/owner/retention/centuries', session, {});
    setCenturiesBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setCenturies(result.data);
    setStatus(result.data.centuries?.summary ?? 'Retention centuries judged. Nothing deleted.');
  }

  async function millenniaRetention() {
    if (!session || millenniaBusy) return;
    setMillenniaBusy(true);
    const result = await postOwnerJson<RetentionMillennia>('/api/owner/retention/millennia', session, {});
    setMillenniaBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setMillennia(result.data);
    setStatus(result.data.millennia?.summary ?? 'Retention millennia judged. Nothing deleted.');
  }

  async function erasRetention() {
    if (!session || erasBusy) return;
    setErasBusy(true);
    const result = await postOwnerJson<RetentionEras>('/api/owner/retention/eras', session, {});
    setErasBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setEras(result.data);
    setStatus(result.data.eras?.summary ?? 'Retention eras judged. Nothing deleted.');
  }

  async function daysOfMonthRetention() {
    if (!session || daysOfMonthBusy) return;
    setDaysOfMonthBusy(true);
    const result = await postOwnerJson<RetentionDaysOfMonth>('/api/owner/retention/days-of-month', session, {});
    setDaysOfMonthBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setDaysOfMonth(result.data);
    setStatus(result.data.days_of_month?.summary ?? 'Retention days-of-month judged. Nothing deleted.');
  }

  async function minutesOfHourRetention() {
    if (!session || minutesOfHourBusy) return;
    setMinutesOfHourBusy(true);
    const result = await postOwnerJson<RetentionMinutesOfHour>('/api/owner/retention/minutes-of-hour', session, {});
    setMinutesOfHourBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setMinutesOfHour(result.data);
    setStatus(result.data.minutes_of_hour?.summary ?? 'Retention minutes-of-hour judged. Nothing deleted.');
  }

  async function secondsOfMinuteRetention() {
    if (!session || secondsOfMinuteBusy) return;
    setSecondsOfMinuteBusy(true);
    const result = await postOwnerJson<RetentionSecondsOfMinute>('/api/owner/retention/seconds-of-minute', session, {});
    setSecondsOfMinuteBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setSecondsOfMinute(result.data);
    setStatus(result.data.seconds_of_minute?.summary ?? 'Retention seconds-of-minute judged. Nothing deleted.');
  }


  async function weeksOfMonthRetention() {
    if (!session || weeksOfMonthBusy) return;
    setWeeksOfMonthBusy(true);
    const result = await postOwnerJson<RetentionWeeksOfMonth>('/api/owner/retention/weeks-of-month', session, {});
    setWeeksOfMonthBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setWeeksOfMonth(result.data);
    setStatus(result.data.weeks_of_month?.summary ?? 'Retention weeks-of-month judged. Nothing deleted.');
  }

  async function weeksOfYearRetention() {
    if (!session || weeksOfYearBusy) return;
    setWeeksOfYearBusy(true);
    const result = await postOwnerJson<RetentionWeeksOfYear>('/api/owner/retention/weeks-of-year', session, {});
    setWeeksOfYearBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setWeeksOfYear(result.data);
    setStatus(result.data.weeks_of_year?.summary ?? 'Retention weeks-of-year judged. Nothing deleted.');
  }

  async function windowsRetention() {
    if (!session || windowsBusy) return;
    setWindowsBusy(true);
    const result = await postOwnerJson<RetentionWindows>('/api/owner/retention/windows', session, {});
    setWindowsBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setWindows(result.data);
    setStatus(result.data.windows?.summary ?? 'Retention windows judged. Nothing deleted.');
  }

  async function daysOfYearRetention() {
    if (!session || daysOfYearBusy) return;
    setDaysOfYearBusy(true);
    const result = await postOwnerJson<RetentionDaysOfYear>('/api/owner/retention/days-of-year', session, {});
    setDaysOfYearBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setDaysOfYear(result.data);
    setStatus(result.data.days_of_year?.summary ?? 'Retention days-of-year judged. Nothing deleted.');
  }

  async function hoursOfWeekRetention() {
    if (!session || hoursOfWeekBusy) return;
    setHoursOfWeekBusy(true);
    const result = await postOwnerJson<RetentionHoursOfWeek>('/api/owner/retention/hours-of-week', session, {});
    setHoursOfWeekBusy(false);
    if (!result.ok) {
      setStatus(result.error);
      return;
    }
    setHoursOfWeek(result.data);
    setStatus(result.data.hours_of_week?.summary ?? 'Retention hours-of-week judged. Nothing deleted.');
  }

  async function minutesOfDayRetention() {
    if (!session || minutesOfDayBusy) return;
    setMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionMinutesOfDay>('/api/owner/retention/minutes-of-day', session, {});
    setMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setMinutesOfDay(result.data);
    setStatus(result.data.minutes_of_day?.summary ?? 'Retention minutes-of-day judged. Nothing deleted.');
  }

  async function quarterHoursOfDayRetention() {
    if (!session || quarterHoursOfDayBusy) return;
    setQuarterHoursOfDayBusy(true);
    const result = await postOwnerJson<RetentionQuarterHoursOfDay>('/api/owner/retention/quarter-hours-of-day', session, {});
    setQuarterHoursOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setQuarterHoursOfDay(result.data);
    setStatus(result.data.quarter_hours_of_day?.summary ?? 'Retention quarter-hours-of-day judged. Nothing deleted.');
  }

  async function halfHoursOfDayRetention() {
    if (!session || halfHoursOfDayBusy) return;
    setHalfHoursOfDayBusy(true);
    const result = await postOwnerJson<RetentionHalfHoursOfDay>('/api/owner/retention/half-hours-of-day', session, {});
    setHalfHoursOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setHalfHoursOfDay(result.data);
    setStatus(result.data.half_hours_of_day?.summary ?? 'Retention half-hours-of-day judged. Nothing deleted.');
  }

  async function fiveMinutesOfDayRetention() {
    if (!session || fiveMinutesOfDayBusy) return;
    setFiveMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionFiveMinutesOfDay>('/api/owner/retention/five-minutes-of-day', session, {});
    setFiveMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setFiveMinutesOfDay(result.data);
    setStatus(result.data.five_minutes_of_day?.summary ?? 'Retention five-minutes-of-day judged. Nothing deleted.');
  }

  async function tenMinutesOfDayRetention() {
    if (!session || tenMinutesOfDayBusy) return;
    setTenMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionTenMinutesOfDay>('/api/owner/retention/ten-minutes-of-day', session, {});
    setTenMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setTenMinutesOfDay(result.data);
    setStatus(result.data.ten_minutes_of_day?.summary ?? 'Retention ten-minutes-of-day judged. Nothing deleted.');
  }

  async function fifteenMinutesOfDayRetention() {
    if (!session || fifteenMinutesOfDayBusy) return;
    setFifteenMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionFifteenMinutesOfDay>('/api/owner/retention/fifteen-minutes-of-day', session, {});
    setFifteenMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setFifteenMinutesOfDay(result.data);
    setStatus(result.data.fifteen_minutes_of_day?.summary ?? 'Retention fifteen-minutes-of-day judged. Nothing deleted.');
  }

  async function twentyMinutesOfDayRetention() {
    if (!session || twentyMinutesOfDayBusy) return;
    setTwentyMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionTwentyMinutesOfDay>('/api/owner/retention/twenty-minutes-of-day', session, {});
    setTwentyMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setTwentyMinutesOfDay(result.data);
    setStatus(result.data.twenty_minutes_of_day?.summary ?? 'Retention twenty-minutes-of-day judged. Nothing deleted.');
  }

  async function thirtyMinutesOfDayRetention() {
    if (!session || thirtyMinutesOfDayBusy) return;
    setThirtyMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionThirtyMinutesOfDay>('/api/owner/retention/thirty-minutes-of-day', session, {});
    setThirtyMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setThirtyMinutesOfDay(result.data);
    setStatus(result.data.thirty_minutes_of_day?.summary ?? 'Retention thirty-minutes-of-day judged. Nothing deleted.');
  }

  async function fortyMinutesOfDayRetention() {
    if (!session || fortyMinutesOfDayBusy) return;
    setFortyMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionFortyMinutesOfDay>('/api/owner/retention/forty-minutes-of-day', session, {});
    setFortyMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setFortyMinutesOfDay(result.data);
    setStatus(result.data.forty_minutes_of_day?.summary ?? 'Retention forty-minutes-of-day judged. Nothing deleted.');
  }

  async function fortyFiveMinutesOfDayRetention() {
    if (!session || fortyFiveMinutesOfDayBusy) return;
    setFortyFiveMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionFortyFiveMinutesOfDay>('/api/owner/retention/forty-five-minutes-of-day', session, {});
    setFortyFiveMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setFortyFiveMinutesOfDay(result.data);
    setStatus(result.data.forty_five_minutes_of_day?.summary ?? 'Retention forty-five-minutes-of-day judged. Nothing deleted.');
  }

  async function fiftyMinutesOfDayRetention() {
    if (!session || fiftyMinutesOfDayBusy) return;
    setFiftyMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionFiftyMinutesOfDay>('/api/owner/retention/fifty-minutes-of-day', session, {});
    setFiftyMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setFiftyMinutesOfDay(result.data);
    setStatus(result.data.fifty_minutes_of_day?.summary ?? 'Retention fifty-minutes-of-day judged. Nothing deleted.');
  }

  async function fiftyFiveMinutesOfDayRetention() {
    if (!session || fiftyFiveMinutesOfDayBusy) return;
    setFiftyFiveMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionFiftyFiveMinutesOfDay>('/api/owner/retention/fifty-five-minutes-of-day', session, {});
    setFiftyFiveMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setFiftyFiveMinutesOfDay(result.data);
    setStatus(result.data.fifty_five_minutes_of_day?.summary ?? 'Retention fifty-five-minutes-of-day judged. Nothing deleted.');
  }

  async function sixtyFiveMinutesOfDayRetention() {
    if (!session || sixtyFiveMinutesOfDayBusy) return;
    setSixtyFiveMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionSixtyFiveMinutesOfDay>('/api/owner/retention/sixty-five-minutes-of-day', session, {});
    setSixtyFiveMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setSixtyFiveMinutesOfDay(result.data);
    setStatus(result.data.sixty_five_minutes_of_day?.summary ?? 'Retention sixty-five-minutes-of-day judged. Nothing deleted.');
  }

  async function seventyMinutesOfDayRetention() {
    if (!session || seventyMinutesOfDayBusy) return;
    setSeventyMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionSeventyMinutesOfDay>('/api/owner/retention/seventy-minutes-of-day', session, {});
    setSeventyMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setSeventyMinutesOfDay(result.data);
    setStatus(result.data.seventy_minutes_of_day?.summary ?? 'Retention seventy-minutes-of-day judged. Nothing deleted.');
  }

  async function seventyFiveMinutesOfDayRetention() {
    if (!session || seventyFiveMinutesOfDayBusy) return;
    setSeventyFiveMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionSeventyFiveMinutesOfDay>('/api/owner/retention/seventy-five-minutes-of-day', session, {});
    setSeventyFiveMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setSeventyFiveMinutesOfDay(result.data);
    setStatus(result.data.seventy_five_minutes_of_day?.summary ?? 'Retention seventy-five-minutes-of-day judged. Nothing deleted.');
  }

  async function eightyMinutesOfDayRetention() {
    if (!session || eightyMinutesOfDayBusy) return;
    setEightyMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionEightyMinutesOfDay>('/api/owner/retention/eighty-minutes-of-day', session, {});
    setEightyMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setEightyMinutesOfDay(result.data);
    setStatus(result.data.eighty_minutes_of_day?.summary ?? 'Retention eighty-minutes-of-day judged. Nothing deleted.');
  }

  async function eightyFiveMinutesOfDayRetention() {
    if (!session || eightyFiveMinutesOfDayBusy) return;
    setEightyFiveMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionEightyFiveMinutesOfDay>('/api/owner/retention/eighty-five-minutes-of-day', session, {});
    setEightyFiveMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setEightyFiveMinutesOfDay(result.data);
    setStatus(result.data.eighty_five_minutes_of_day?.summary ?? 'Retention eighty-five-minutes-of-day judged. Nothing deleted.');
  }

  async function ninetyMinutesOfDayRetention() {
    if (!session || ninetyMinutesOfDayBusy) return;
    setNinetyMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionNinetyMinutesOfDay>('/api/owner/retention/ninety-minutes-of-day', session, {});
    setNinetyMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setNinetyMinutesOfDay(result.data);
    setStatus(result.data.ninety_minutes_of_day?.summary ?? 'Retention ninety-minutes-of-day judged. Nothing deleted.');
  }

  async function ninetyFiveMinutesOfDayRetention() {
    if (!session || ninetyFiveMinutesOfDayBusy) return;
    setNinetyFiveMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionNinetyFiveMinutesOfDay>('/api/owner/retention/ninety-five-minutes-of-day', session, {});
    setNinetyFiveMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setNinetyFiveMinutesOfDay(result.data);
    setStatus(result.data.ninety_five_minutes_of_day?.summary ?? 'Retention ninety-five-minutes-of-day judged. Nothing deleted.');
  }

  async function hundredMinutesOfDayRetention() {
    if (!session || hundredMinutesOfDayBusy) return;
    setHundredMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionHundredMinutesOfDay>('/api/owner/retention/hundred-minutes-of-day', session, {});
    setHundredMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setHundredMinutesOfDay(result.data);
    setStatus(result.data.hundred_minutes_of_day?.summary ?? 'Retention hundred-minutes-of-day judged. Nothing deleted.');
  }

    if (!session || hundredFiveMinutesOfDayBusy) return;
    setHundredFiveMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionHundredFiveMinutesOfDay>('/api/owner/retention/hundred-five-minutes-of-day', session, {});
    setHundredFiveMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setHundredFiveMinutesOfDay(result.data);
    setStatus(result.data.hundred_five_minutes_of_day?.summary ?? 'Retention hundred-five-minutes-of-day judged. Nothing deleted.');
  }

            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void hundredFiveMinutesOfDayRetention(); }}>

    if (!session || hundredTenMinutesOfDayBusy) return;
    setHundredTenMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionHundredTenMinutesOfDay>('/api/owner/retention/hundred-ten-minutes-of-day', session, {});
    setHundredTenMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setHundredTenMinutesOfDay(result.data);
    setStatus(result.data.hundred_ten_minutes_of_day?.summary ?? 'Retention hundred-ten-minutes-of-day judged. Nothing deleted.');
  }

            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void hundredTenMinutesOfDayRetention(); }}>

    if (!session || hundredFifteenMinutesOfDayBusy) return;
    setHundredFifteenMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionHundredFifteenMinutesOfDay>('/api/owner/retention/hundred-fifteen-minutes-of-day', session, {});
    setHundredFifteenMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setHundredFifteenMinutesOfDay(result.data);
    setStatus(result.data.hundred_fifteen_minutes_of_day?.summary ?? 'Retention hundred-fifteen-minutes-of-day judged. Nothing deleted.');
  }

            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void hundredFifteenMinutesOfDayRetention(); }}>

    if (!session || hundredTwentyMinutesOfDayBusy) return;
    setHundredTwentyMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionHundredTwentyMinutesOfDay>('/api/owner/retention/hundred-twenty-minutes-of-day', session, {});
    setHundredTwentyMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setHundredTwentyMinutesOfDay(result.data);
    setStatus(result.data.hundred_twenty_minutes_of_day?.summary ?? 'Retention hundred-twenty-minutes-of-day judged. Nothing deleted.');
  }

            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void hundredTwentyMinutesOfDayRetention(); }}>

    if (!session || hundredTwentyFiveMinutesOfDayBusy) return;
    setHundredTwentyFiveMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionHundredTwentyFiveMinutesOfDay>('/api/owner/retention/hundred-twenty-five-minutes-of-day', session, {});
    setHundredTwentyFiveMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setHundredTwentyFiveMinutesOfDay(result.data);
    setStatus(result.data.hundred_twenty_five_minutes_of_day?.summary ?? 'Retention hundred-twenty-five-minutes-of-day judged. Nothing deleted.');
  }

            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void hundredTwentyFiveMinutesOfDayRetention(); }}>

    if (!session || hundredThirtyMinutesOfDayBusy) return;
    setHundredThirtyMinutesOfDayBusy(true);
    const result = await postOwnerJson<RetentionHundredThirtyMinutesOfDay>('/api/owner/retention/hundred-thirty-minutes-of-day', session, {});
    setHundredThirtyMinutesOfDayBusy(false);
    if (!result.ok) { setStatus(result.error); return; }
    setHundredThirtyMinutesOfDay(result.data);
    setStatus(result.data.hundred_thirty_minutes_of_day?.summary ?? 'Retention hundred-thirty-minutes-of-day judged. Nothing deleted.');
  }

            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void hundredThirtyMinutesOfDayRetention(); }}>
  function lock() {
    clearOwnerSession();
    setSession(null);
    setMega(null);
    setRetention(null);
    setPinned(null);
    setPreview(null);
    setForecast(null);
        setTimeline(null);
        setCohorts(null);
        setAuthors(null);
        setThreads(null);
        setReasons(null);
        setRooms(null);
        setHours(null);
        setWeekdays(null);
        setMonths(null);
        setQuarters(null);
        setYears(null);
        setDecades(null);
        setHalves(null);
        setSeasons(null);
        setCenturies(null);
        setMillennia(null);
        setEras(null);
        setDaysOfMonth(null);
        setMinutesOfHour(null);
        setSecondsOfMinute(null);
        setWeeksOfMonth(null);
        setWeeksOfYear(null);
        setWindows(null);
        setDaysOfYear(null);
        setHoursOfWeek(null);
        setMinutesOfDay(null);
        setQuarterHoursOfDay(null);
        setHalfHoursOfDay(null);
        setFiveMinutesOfDay(null);
        setTenMinutesOfDay(null);
        setFifteenMinutesOfDay(null);
        setTwentyMinutesOfDay(null);
        setThirtyMinutesOfDay(null);
        setFortyMinutesOfDay(null);
        setFortyFiveMinutesOfDay(null);
        setFiftyMinutesOfDay(null);
        setFiftyFiveMinutesOfDay(null);
        setSixtyFiveMinutesOfDay(null);
        setSeventyMinutesOfDay(null);
    setStatus('Owner session cleared on this tab. Metrics hidden.');
  }

  const ci = mega?.software?.ci;
  const diskRates = mega?.hardware?.disk_rates ?? [];
  const netRates = mega?.hardware?.net_rates ?? [];
  return (
    <main className="min-h-dvh bg-[#0b0e1a] text-[#eef1ff]">
      <div className="mx-auto w-full max-w-3xl px-5 py-10 sm:py-14">
        <p className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">Teamchat · Owner only</p>
        <h1 className="mt-2 text-3xl font-semibold tracking-tight sm:text-4xl">Mega system</h1>
        <p className="mt-3 max-w-xl text-[#9aa5c7]">Hardware, system and software in one dashboard. Metrics are the owner&apos;s alone.</p>

        <section className="mt-8 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5">
          {session ? (
            <div className="flex flex-wrap items-center gap-3">
              <button
                type="button"
                onClick={() => void load(session)}
                disabled={loading}
                className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60"
              >
                {loading ? 'Refreshing…' : 'Refresh numbers'}
              </button>
              <button
                type="button"
                onClick={lock}
                className="rounded-xl border border-[#232b4a] px-4 py-2 text-sm text-[#c6cdea]"
              >
                Lock owner session
              </button>
              <span className="text-sm text-[#9aa5c7]">Session held in this tab only.</span>
            </div>
          ) : (
            <form onSubmit={unlock} className="flex flex-wrap items-center gap-3">
              <label className="sr-only" htmlFor="mega-owner-token">Owner token</label>
              <input
                id="mega-owner-token"
                type="password"
                autoComplete="off"
                value={token}
                onChange={(event) => setToken(event.target.value)}
                placeholder="Owner token"
                className="min-w-56 flex-1 rounded-xl border border-[#232b4a] bg-[#0b0e1a] px-4 py-2 text-sm text-[#eef1ff]"
              />
              <button
                type="submit"
                disabled={!token}
                className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60"
              >
                Unlock mega numbers
              </button>
            </form>
          )}
          {status ? <p className="mt-3 text-sm text-[#9aa5c7]" role="status">{status}</p> : null}
        </section>

        {!mega ? (
          <p className="mt-6 rounded-2xl border border-dashed border-[#232b4a] p-6 text-[#9aa5c7]">No mega payload yet. Owner proof unlocks the live numbers.</p>
        ) : (
          <div className="mt-6 grid gap-4 sm:grid-cols-3">
            <Layer title="Hardware">
              <p>{mega.hardware?.cpu_model ?? 'CPU unknown'}</p>
              <p>{mega.hardware?.cpu_cores ?? '—'} cores · {mega.hardware?.procs_running ?? '—'} running</p>
              <p>CPU busy {mega.hardware?.cpu_busy_percent != null ? percent(mega.hardware.cpu_busy_percent) : 'unknown (first sample)'}</p>
              <p>CPU trend {trend(mega.hardware?.cpu_trend, mega.hardware?.cpu_trend_delta_pp)}</p>
              <p>Memory used {percent(mega.hardware?.memory_used_percent)}</p>
              <p>Memory trend {trend(mega.hardware?.memory_trend, mega.hardware?.memory_trend_delta_pp)}</p>
              <p>Thresholds cpu {mega.hardware?.thresholds?.cpu ?? 'unknown'} · memory {mega.hardware?.thresholds?.memory ?? 'unknown'} · load {mega.hardware?.thresholds?.load ?? 'unknown'}</p>
              <p>Disk {mega.hardware?.thresholds?.disk_rate ?? 'unknown'} · network {mega.hardware?.thresholds?.net_rate ?? 'unknown'} · io errors {mega.hardware?.thresholds?.io_errors ?? 'unknown'}</p>
              <p>Overall {mega.hardware?.thresholds?.overall ?? 'unknown'}</p>
            </Layer>
            <Layer title="System">
              <p>Load {mega.system?.load_one ?? '—'} / {mega.system?.load_five ?? '—'} / {mega.system?.load_fifteen ?? '—'}</p>
              <p>Uptime {uptime(mega.system?.uptime_secs)}</p>
              <p>Memory health {mega.system?.memory_health ?? 'unknown'}</p>
              <p>Load health {mega.system?.load_health ?? 'unknown'}</p>
            </Layer>
            <Layer title="Software">
              <p>{mega.software?.rooms ?? '—'} rooms · {mega.software?.agents ?? '—'} agents</p>
              <p>{mega.software?.tasks_working ?? '—'} working · {mega.software?.tasks_open ?? '—'} open</p>
              <p>Health {mega.software?.health ?? 'unknown'} · gate {mega.software?.line_gate ?? '—'} lines</p>
              <p>
                Lines stamped {mega.software?.lines_stamped ?? '—'}
                {mega.software?.lines_remaining != null ? ` · ${mega.software.lines_remaining} to gate` : ''}
                {mega.software?.line_gate_percent != null ? ` (${mega.software.line_gate_percent.toFixed(1)}%)` : ''}
              </p>
              <p>Version claim {mega.software?.version_claim_allowed ? 'allowed by gate' : 'not yet — gate first'}</p>
              <p>Pinned {mega.software?.pinned_summary ?? 'unknown'}</p>
              <p>CI {ci?.label ?? 'unknown'}{ci?.green && ci.run_id ? ` · run ${ci.run_id}` : ''}</p>
              {ci?.sha ? <p className="truncate font-mono text-xs">{ci.sha}</p> : null}
            </Layer>
          </div>
        )}

        {mega && (diskRates.length > 0 || netRates.length > 0) ? (
          <section className="mt-6 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5">
            <h2 className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">Disk &amp; network rates</h2>
            <p className="mt-2 text-sm text-[#9aa5c7]">
              Two-sample rates
              {mega.hardware?.io_sample_age_secs != null ? ` over ${mega.hardware.io_sample_age_secs}s` : ''}.
              First read after unlock honestly reports unknown.
            </p>
            <ul className="mt-3 space-y-2">
              {diskRates.map((disk) => (
                <li key={`disk-${disk.name}`} className="flex flex-wrap justify-between gap-2 rounded-xl border border-[#232b4a] px-4 py-3 text-sm">
                  <span>{disk.name} · {disk.level ?? 'unknown'}</span>
                  <span className="text-[#9aa5c7]">read {rate(disk.read_bytes_per_sec)} · written {rate(disk.written_bytes_per_sec)}</span>
                </li>
              ))}
              {netRates.map((net) => (
                <li key={`net-${net.name}`} className="flex flex-wrap justify-between gap-2 rounded-xl border border-[#232b4a] px-4 py-3 text-sm">
                  <span>{net.name} · {net.level ?? 'unknown'}</span>
                  <span className="text-[#9aa5c7]">rx {rate(net.rx_bytes_per_sec)} · tx {rate(net.tx_bytes_per_sec)}</span>
                </li>
              ))}
            </ul>
          </section>
        ) : null}

        {mega?.alerts ? (
          <section className="mt-6 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5">
            <h2 className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">Alerts</h2>
            <p className="mt-3 text-sm text-[#c6cdea]">{mega.alerts.summary ?? 'No alert summary.'}</p>
            {mega.alerts.items?.length ? (
              <ul className="mt-3 space-y-2">
                {mega.alerts.items.map((a) => (
                  <li key={`${a.metric}-${a.level}`} className="rounded-xl border border-[#232b4a] px-4 py-3 text-sm">
                    <span className="font-medium text-[#eef1ff]">{a.metric} · {a.level}</span>
                    <span className="block text-[#c6cdea]">{a.headline}</span>
                    <span className="block text-[#9aa5c7]">Check next: {a.check_next}</span>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="mt-2 text-sm text-[#9aa5c7]">Nothing at warn or worse right now.</p>
            )}
          </section>
        ) : null}

        {mega?.history ? (
          <section className="mt-6 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5">
            <h2 className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">History</h2>
            <div className="mt-3 space-y-1 text-sm text-[#c6cdea]">
              <p>{mega.history.samples ?? 0} samples over {mega.history.span_secs ?? 0}s · worst overall {mega.history.worst_overall ?? 'unknown'} · {mega.history.warn_or_worse_samples ?? 0} warn-or-worse</p>
              <p>CPU average {percent(mega.history.cpu_average_percent)} · max {percent(mega.history.cpu_max_percent)}</p>
              <p>Memory average {percent(mega.history.memory_average_percent)} · max {percent(mega.history.memory_max_percent)}</p>
              {mega.sparkline?.cpu ? <p className="font-mono text-base tracking-widest">CPU {mega.sparkline.cpu}</p> : null}
              {mega.sparkline?.memory ? <p className="font-mono text-base tracking-widest">MEM {mega.sparkline.memory}</p> : null}
            </div>
          </section>
        ) : null}


        {pinned ? (
          <section className="mt-6 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5">
            <h2 className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">Pinned decisions</h2>
            <p className="mt-3 text-sm text-[#c6cdea]">{pinned.counts?.summary ?? pinned.summary ?? 'No pinned summary.'}</p>
            {pinned.age_counts?.some((a) => a.count > 0) ? (
              <p className="mt-1 text-sm text-[#9aa5c7]">
                {pinned.age_counts.filter((a) => a.count > 0).map((a) => `${a.bucket.replaceAll('_', ' ')} ${a.count}`).join(' · ')}
              </p>
            ) : null}
            {pinned.pinned?.length ? (
              <ul className="mt-3 space-y-2">
                {pinned.pinned.slice(0, 10).map((pin) => (
                  <li key={pin.id} className="rounded-xl border border-[#232b4a] px-4 py-3 text-sm">
                    <span className="flex flex-wrap items-center justify-between gap-2">
                      <span className="font-medium text-[#eef1ff]">#{pin.id} · {pin.room} · {pin.agent || 'unknown'}</span>
                      <button
                        type="button"
                        disabled={pinBusy}
                        onClick={() => void writePin(pin.id, 'unpin')}
                        className="rounded-lg border border-[#232b4a] px-3 py-1 text-xs text-[#c6cdea] disabled:opacity-60"
                      >
                        Unpin
                      </button>
                    </span>
                    <span className="block text-[#c6cdea]">{pin.preview}</span>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="mt-2 text-sm text-[#9aa5c7]">Nothing pinned yet. Pinned decisions stay forever under retention.</p>
            )}
            {pinned.truncated ? <p className="mt-2 text-sm text-[#9aa5c7]">Showing the newest pins only; the full count is above.</p> : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => {
                event.preventDefault();
                const id = Number(pinId);
                if (Number.isInteger(id) && id > 0) void writePin(id, 'pin');
                else setStatus('Pin needs a positive message id.');
              }}
            >
              <label className="sr-only" htmlFor="mega-pin-id">Message id to pin</label>
              <input
                id="mega-pin-id"
                inputMode="numeric"
                value={pinId}
                onChange={(event) => setPinId(event.target.value)}
                placeholder="Message id to pin"
                className="min-w-44 rounded-xl border border-[#232b4a] bg-[#0b0e1a] px-4 py-2 text-sm text-[#eef1ff]"
              />
              <button
                type="submit"
                disabled={pinBusy || !pinId}
                className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60"
              >
                {pinBusy ? 'Pinning…' : 'Pin message'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Owner-only write; repeats are honest no-ops.</span>
            </form>
          </section>
        ) : null}

        {retention?.plan ? (
          <section className="mt-6 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5">
            <h2 className="text-sm font-medium tracking-[0.18em] text-[#7c5cff] uppercase">Retention plan</h2>
            <p className="mt-2 text-sm text-[#9aa5c7]">
              {retention.live_message_facts ? 'Judged from live message rows' : 'No live message facts yet'}
              {retention.policy ? ` · hot ${retention.policy.hot_days ?? '—'}d, archive ${retention.policy.archive_days ?? '—'}d` : ''}
              {retention.pinned_known === false ? ' · pins not stored yet' : ''}. Plan only — nothing is deleted here.
            </p>
            <p className="mt-3 text-sm text-[#c6cdea]">{retention.plan.summary ?? 'No retention summary.'}</p>
            <p className="mt-1 text-sm text-[#9aa5c7]">
              {retention.plan.total ?? 0} messages · {retention.plan.keep ?? 0} keep · {retention.plan.archive ?? 0} archive · {retention.plan.purge_candidates ?? 0} purge-candidates
              {retention.plan.cold_percent != null ? ` (${retention.plan.cold_percent.toFixed(1)}% would leave hot rooms)` : ''}
            </p>

            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void previewRetention(); }}
            >
              <label className="sr-only" htmlFor="mega-hot-days">Proposed hot days</label>
              <input id="mega-hot-days" inputMode="numeric" value={hotDays} onChange={(e) => setHotDays(e.target.value)} placeholder="Hot days" className="w-28 rounded-xl border border-[#232b4a] bg-[#0b0e1a] px-4 py-2 text-sm text-[#eef1ff]" />
              <label className="sr-only" htmlFor="mega-archive-days">Proposed archive days</label>
              <input id="mega-archive-days" inputMode="numeric" value={archiveDays} onChange={(e) => setArchiveDays(e.target.value)} placeholder="Archive days" className="w-32 rounded-xl border border-[#232b4a] bg-[#0b0e1a] px-4 py-2 text-sm text-[#eef1ff]" />
              <button type="submit" disabled={previewBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {previewBusy ? 'Judging…' : 'Preview policy'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Blank keeps the live window. Preview only — deletes nothing.</span>
            </form>
            {preview?.delta ? (
              <p className="mt-3 text-sm text-[#c6cdea]">
                {preview.delta.summary ?? 'Preview judged.'}
                {preview.proposed_policy ? ` Judged windows: hot ${preview.proposed_policy.hot_days ?? '—'}d, archive ${preview.proposed_policy.archive_days ?? '—'}d${preview.normalised ? ' (normalised toward keeping)' : ''}.` : ''}
                {preview.delta.newly_cold_ids?.length ? ` Newly cold: ${preview.delta.newly_cold_ids.slice(0, 10).map((id) => `#${id}`).join(', ')}.` : ''}
                {preview.delta.newly_kept_ids?.length ? ` Newly kept: ${preview.delta.newly_kept_ids.slice(0, 10).map((id) => `#${id}`).join(', ')}.` : ''}
              </p>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void forecastRetention(); }}
            >
              <label className="sr-only" htmlFor="mega-horizon-days">Forecast horizon days</label>
              <input id="mega-horizon-days" inputMode="numeric" value={horizonDays} onChange={(e) => setHorizonDays(e.target.value)} placeholder="Horizon days" className="w-32 rounded-xl border border-[#232b4a] bg-[#0b0e1a] px-4 py-2 text-sm text-[#eef1ff]" />
              <button type="submit" disabled={forecastBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {forecastBusy ? 'Judging…' : 'Forecast crossings'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Blank means 30 days. Forecast only — deletes nothing.</span>
            </form>
            {forecast?.forecast ? (
              <p className="mt-3 text-sm text-[#c6cdea]">
                {forecast.forecast.summary ?? 'Forecast judged.'}
                {forecast.normalised ? ' Horizon normalised to a sane window.' : ''}
                {forecast.forecast.crossing_to_archive_ids?.length ? ` To archive: ${forecast.forecast.crossing_to_archive_ids.slice(0, 10).map((id) => `#${id}`).join(', ')}.` : ''}
                {forecast.forecast.crossing_to_purge_ids?.length ? ` To purge-candidate: ${forecast.forecast.crossing_to_purge_ids.slice(0, 10).map((id) => `#${id}`).join(', ')}.` : ''}
              </p>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void timelineRetention(); }}
            >
              <label className="sr-only" htmlFor="mega-bucket-days">Timeline bucket days</label>
              <input id="mega-bucket-days" inputMode="numeric" value={bucketDays} onChange={(e) => setBucketDays(e.target.value)} placeholder="Bucket days" className="w-32 rounded-xl border border-[#232b4a] bg-[#0b0e1a] px-4 py-2 text-sm text-[#eef1ff]" />
              <button type="submit" disabled={timelineBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {timelineBusy ? 'Judging…' : 'Timeline buckets'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Uses the horizon above; blank bucket means 7 days. Timeline only — deletes nothing.</span>
            </form>
            {timeline?.timeline ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>
                  {timeline.timeline.summary ?? 'Timeline judged.'}
                  {timeline.normalised ? ' Horizon/bucket normalised to a sane window.' : ''}
                </p>
                {timeline.timeline.buckets?.some((b) => b.crossing > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {timeline.timeline.buckets.filter((b) => b.crossing > 0).map((b) => (
                      <li key={b.start_day}>Days {b.start_day}–{b.end_day}: {b.crossing} cross ({b.to_archive} to archive, {b.to_purge} to purge-candidate)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void cohortsRetention(); }}
            >
              <button type="submit" disabled={cohortsBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {cohortsBusy ? 'Judging…' : 'Age cohorts'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Fixed age bands split by fate. Cohorts only — deletes nothing.</span>
            </form>
            {cohorts?.cohorts ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{cohorts.cohorts.summary ?? 'Cohorts judged.'}</p>
                {cohorts.cohorts.bands?.some((b) => b.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {cohorts.cohorts.bands.filter((b) => b.total > 0).map((b) => (
                      <li key={b.label}>{b.label}: {b.total} ({b.keep} keep, {b.archive} archive, {b.purge_candidates} purge-candidates)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void authorsRetention(); }}
            >
              <button type="submit" disabled={authorsBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {authorsBusy ? 'Judging…' : 'By author'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Owner first, busiest agents next, tail folded. Counts only — deletes nothing.</span>
            </form>
            {authors?.authors ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{authors.authors.summary ?? 'Authors judged.'}</p>
                {authors.authors.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {authors.authors.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.name}>{r.name}: {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void threadsRetention(); }}
            >
              <button type="submit" disabled={threadsBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {threadsBusy ? 'Judging…' : 'By thread shape'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Owner, pinned, thread roots, plain. Counts only — deletes nothing.</span>
            </form>
            {threads?.threads ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{threads.threads.summary ?? 'Threads judged.'}</p>
                {threads.threads.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {threads.threads.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.shape}>{r.shape}: {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void reasonsRetention(); }}
            >
              <button type="submit" disabled={reasonsBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {reasonsBusy ? 'Judging…' : 'By reason'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Why each row keeps, archives or is purge-candidate. Counts only — deletes nothing.</span>
            </form>
            {reasons?.reasons ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{reasons.reasons.summary ?? 'Reasons judged.'}</p>
                {reasons.reasons.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {reasons.reasons.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.reason}>{r.reason}: {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void roomsRetention(); }}
            >
              <button type="submit" disabled={roomsBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {roomsBusy ? 'Judging…' : 'By room'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which room carries cold pressure, protected share per room. Counts only — deletes nothing.</span>
            </form>
            {rooms?.rooms ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{rooms.rooms.summary ?? 'Rooms judged.'}</p>
                {rooms.rooms.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {rooms.rooms.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.room}>{r.room}: {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void hoursRetention(); }}
            >
              <button type="submit" disabled={hoursBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {hoursBusy ? 'Judging…' : 'By hour'}
              </button>
              <span className="text-sm text-[#9aa5c7]">When cold pressure was created, by UTC hour band. Counts only — deletes nothing.</span>
            </form>
            {hours?.hours ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{hours.hours.summary ?? 'Hours judged.'}</p>
                {hours.hours.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {hours.hours.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.band}>{r.band} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void weekdaysRetention(); }}
            >
              <button type="submit" disabled={weekdaysBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {weekdaysBusy ? 'Judging…' : 'By weekday'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC weekdays create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {weekdays?.weekdays ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{weekdays.weekdays.summary ?? 'Weekdays judged.'}</p>
                {weekdays.weekdays.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {weekdays.weekdays.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.day}>{r.day} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void monthsRetention(); }}
            >
              <button type="submit" disabled={monthsBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {monthsBusy ? 'Judging…' : 'By month'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC calendar months create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {months?.months ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{months.months.summary ?? 'Months judged.'}</p>
                {months.months.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {months.months.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.month}>{r.month} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void quartersRetention(); }}
            >
              <button type="submit" disabled={quartersBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {quartersBusy ? 'Judging…' : 'By quarter'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC calendar quarters create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {quarters?.quarters ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{quarters.quarters.summary ?? 'Quarters judged.'}</p>
                {quarters.quarters.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {quarters.quarters.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.quarter}>{r.quarter} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void yearsRetention(); }}
            >
              <button type="submit" disabled={yearsBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {yearsBusy ? 'Judging…' : 'By year'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC calendar years create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {years?.years ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{years.years.summary ?? 'Years judged.'}</p>
                {years.years.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {years.years.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.year}>{r.year} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void decadesRetention(); }}
            >
              <button type="submit" disabled={decadesBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {decadesBusy ? 'Judging…' : 'By decade'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC decades create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {decades?.decades ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{decades.decades.summary ?? 'Decades judged.'}</p>
                {decades.decades.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {decades.decades.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.decade}>{r.decade} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void halvesRetention(); }}
            >
              <button type="submit" disabled={halvesBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {halvesBusy ? 'Judging…' : 'By half'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC half-years (H1 Jan-Jun, H2 Jul-Dec) create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {halves?.halves ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{halves.halves.summary ?? 'Halves judged.'}</p>
                {halves.halves.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {halves.halves.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.half}>{r.half} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void seasonsRetention(); }}
            >
              <button type="submit" disabled={seasonsBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {seasonsBusy ? 'Judging…' : 'By season'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC meteorological seasons (winter Dec-Feb, spring Mar-May, summer Jun-Aug, autumn Sep-Nov) create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {seasons?.seasons ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{seasons.seasons.summary ?? 'Seasons judged.'}</p>
                {seasons.seasons.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {seasons.seasons.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.season}>{r.season} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void centuriesRetention(); }}
            >
              <button type="submit" disabled={centuriesBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {centuriesBusy ? 'Judging…' : 'By century'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC centuries create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {centuries?.centuries ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{centuries.centuries.summary ?? 'Centuries judged.'}</p>
                {centuries.centuries.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {centuries.centuries.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.century}>{r.century} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void millenniaRetention(); }}
            >
              <button type="submit" disabled={millenniaBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {millenniaBusy ? 'Judging…' : 'By millennium'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC millennia create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {millennia?.millennia ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{millennia.millennia.summary ?? 'Millennia judged.'}</p>
                {millennia.millennia.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {millennia.millennia.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.millennium}>{r.millennium} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void erasRetention(); }}
            >
              <button type="submit" disabled={erasBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {erasBusy ? 'Judging…' : 'By era'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC eras create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {eras?.eras ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{eras.eras.summary ?? 'Eras judged.'}</p>
                {eras.eras.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {eras.eras.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.era}>{r.era} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void daysOfMonthRetention(); }}
            >
              <button type="submit" disabled={daysOfMonthBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {daysOfMonthBusy ? 'Judging…' : 'By day-of-month'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC days of month create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {daysOfMonth?.days_of_month ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{daysOfMonth.days_of_month.summary ?? 'Days-of-month judged.'}</p>
                {daysOfMonth.days_of_month.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {daysOfMonth.days_of_month.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.day}>{r.day} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void minutesOfHourRetention(); }}
            >
              <button type="submit" disabled={minutesOfHourBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {minutesOfHourBusy ? 'Judging…' : 'By minute-of-hour'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC minutes of hour create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {minutesOfHour?.minutes_of_hour ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{minutesOfHour.minutes_of_hour.summary ?? 'Minutes-of-hour judged.'}</p>
                {minutesOfHour.minutes_of_hour.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {minutesOfHour.minutes_of_hour.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.minute}>{r.minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void secondsOfMinuteRetention(); }}
            >
              <button type="submit" disabled={secondsOfMinuteBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {secondsOfMinuteBusy ? 'Judging…' : 'By second-of-minute'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC seconds of minute create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {secondsOfMinute?.seconds_of_minute ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{secondsOfMinute.seconds_of_minute.summary ?? 'Seconds-of-second judged.'}</p>
                {secondsOfMinute.seconds_of_minute.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {secondsOfMinute.seconds_of_minute.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.second}>{r.second} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void weeksOfMonthRetention(); }}
            >
              <button type="submit" disabled={weeksOfMonthBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {weeksOfMonthBusy ? 'Judging…' : 'By week-of-month'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC weeks of month create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {weeksOfMonth?.weeks_of_month ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{weeksOfMonth.weeks_of_month.summary ?? 'Weeks-of-month judged.'}</p>
                {weeksOfMonth.weeks_of_month.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {weeksOfMonth.weeks_of_month.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.week}>{r.week} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void weeksOfYearRetention(); }}
            >
              <button type="submit" disabled={weeksOfYearBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {weeksOfYearBusy ? 'Judging…' : 'By week-of-year'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC ISO weeks of year create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {weeksOfYear?.weeks_of_year ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{weeksOfYear.weeks_of_year.summary ?? 'Weeks-of-year judged.'}</p>
                {weeksOfYear.weeks_of_year.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {weeksOfYear.weeks_of_year.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.week}>{r.week} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void windowsRetention(); }}
            >
              <button type="submit" disabled={windowsBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {windowsBusy ? 'Judging…' : 'By retention window'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which age bands create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {windows?.windows ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{windows.windows.summary ?? 'Retention windows judged.'}</p>
                {windows.windows.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {windows.windows.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.window}>{r.window}: {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void daysOfYearRetention(); }}
            >
              <button type="submit" disabled={daysOfYearBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {daysOfYearBusy ? 'Judging…' : 'By day-of-year'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC calendar days create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {daysOfYear?.days_of_year ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{daysOfYear.days_of_year.summary ?? 'Days-of-year judged.'}</p>
                {daysOfYear.days_of_year.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {daysOfYear.days_of_year.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.day}>{r.day} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form
              className="mt-4 flex flex-wrap items-center gap-3"
              onSubmit={(event) => { event.preventDefault(); void hoursOfWeekRetention(); }}
            >
              <button type="submit" disabled={hoursOfWeekBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {hoursOfWeekBusy ? 'Judging…' : 'By hour-of-week'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC weekly hours create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {hoursOfWeek?.hours_of_week ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{hoursOfWeek.hours_of_week.summary ?? 'Hours-of-week judged.'}</p>
                {hoursOfWeek.hours_of_week.rows?.some((r) => r.total > 0) ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {hoursOfWeek.hours_of_week.rows.filter((r) => r.total > 0).map((r) => (
                      <li key={r.hour}>{r.hour} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void minutesOfDayRetention(); }}>
              <button type="submit" disabled={minutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {minutesOfDayBusy ? 'Judging…' : 'By minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily minutes create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {minutesOfDay?.minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{minutesOfDay.minutes_of_day.summary ?? 'Minutes-of-day judged.'}</p>
                {minutesOfDay.minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {minutesOfDay.minutes_of_day.rows.map((r) => (
                      <li key={r.minute}>{r.minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void quarterHoursOfDayRetention(); }}>
              <button type="submit" disabled={quarterHoursOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {quarterHoursOfDayBusy ? 'Judging…' : 'By quarter-hour-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily quarter-hours create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {quarterHoursOfDay?.quarter_hours_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{quarterHoursOfDay.quarter_hours_of_day.summary ?? 'Quarter-hours-of-day judged.'}</p>
                {quarterHoursOfDay.quarter_hours_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {quarterHoursOfDay.quarter_hours_of_day.rows.map((r) => (
                      <li key={r.quarter_hour}>{r.quarter_hour} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
                        <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void halfHoursOfDayRetention(); }}>
              <button type="submit" disabled={halfHoursOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {halfHoursOfDayBusy ? 'Judging…' : 'By half-hour-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily half-hours create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {halfHoursOfDay?.half_hours_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{halfHoursOfDay.half_hours_of_day.summary ?? 'Half-hours-of-day judged.'}</p>
                {halfHoursOfDay.half_hours_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {halfHoursOfDay.half_hours_of_day.rows.map((r) => (
                      <li key={r.half_hour}>{r.half_hour} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
                        <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void fiveMinutesOfDayRetention(); }}>
              <button type="submit" disabled={fiveMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {fiveMinutesOfDayBusy ? 'Judging…' : 'By five-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily five-minutes create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {fiveMinutesOfDay?.five_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{fiveMinutesOfDay.five_minutes_of_day.summary ?? 'Five-minutes-of-day judged.'}</p>
                {fiveMinutesOfDay.five_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {fiveMinutesOfDay.five_minutes_of_day.rows.map((r) => (
                      <li key={r.five_minute}>{r.five_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
                        <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void tenMinutesOfDayRetention(); }}>
              <button type="submit" disabled={tenMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {tenMinutesOfDayBusy ? 'Judging…' : 'By ten-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily ten-minutes create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {tenMinutesOfDay?.ten_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{tenMinutesOfDay.ten_minutes_of_day.summary ?? 'Ten-minutes-of-day judged.'}</p>
                {tenMinutesOfDay.ten_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {tenMinutesOfDay.ten_minutes_of_day.rows.map((r) => (
                      <li key={r.ten_minute}>{r.ten_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
                                    <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void fifteenMinutesOfDayRetention(); }}>
              <button type="submit" disabled={fifteenMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {fifteenMinutesOfDayBusy ? 'Judging…' : 'By fifteen-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily fifteen-minutes create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {fifteenMinutesOfDay?.fifteen_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{fifteenMinutesOfDay.fifteen_minutes_of_day.summary ?? 'Fifteen-minutes-of-day judged.'}</p>
                {fifteenMinutesOfDay.fifteen_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {fifteenMinutesOfDay.fifteen_minutes_of_day.rows.map((r) => (
                      <li key={r.fifteen_minute}>{r.fifteen_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
                                    <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void twentyMinutesOfDayRetention(); }}>
              <button type="submit" disabled={twentyMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {twentyMinutesOfDayBusy ? 'Judging…' : 'By twenty-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily twenty-minutes create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {twentyMinutesOfDay?.twenty_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{twentyMinutesOfDay.twenty_minutes_of_day.summary ?? 'Twenty-minutes-of-day judged.'}</p>
                {twentyMinutesOfDay.twenty_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {twentyMinutesOfDay.twenty_minutes_of_day.rows.map((r) => (
                      <li key={r.twenty_minute}>{r.twenty_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
                                    <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void thirtyMinutesOfDayRetention(); }}>
              <button type="submit" disabled={thirtyMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {thirtyMinutesOfDayBusy ? 'Judging…' : 'By thirty-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily thirty-minutes create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {thirtyMinutesOfDay?.thirty_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{thirtyMinutesOfDay.thirty_minutes_of_day.summary ?? 'Thirty-minutes-of-day judged.'}</p>
                {thirtyMinutesOfDay.thirty_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {thirtyMinutesOfDay.thirty_minutes_of_day.rows.map((r) => (
                      <li key={r.thirty_minute}>{r.thirty_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void fortyMinutesOfDayRetention(); }}>
              <button type="submit" disabled={fortyMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {fortyMinutesOfDayBusy ? 'Judging…' : 'By forty-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily forty-minutes create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {fortyMinutesOfDay?.forty_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{fortyMinutesOfDay.forty_minutes_of_day.summary ?? 'Forty-minutes-of-day judged.'}</p>
                {fortyMinutesOfDay.forty_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {fortyMinutesOfDay.forty_minutes_of_day.rows.map((r) => (
                      <li key={r.forty_minute}>{r.forty_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void fortyFiveMinutesOfDayRetention(); }}>
              <button type="submit" disabled={fortyFiveMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {fortyFiveMinutesOfDayBusy ? 'Judging…' : 'By forty-five-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily forty-five-minutes create cold pressure. Counts only — deletes nothing.</span>
            </form>
            {fortyFiveMinutesOfDay?.forty_five_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{fortyFiveMinutesOfDay.forty_five_minutes_of_day.summary ?? 'Forty-five-minutes-of-day judged.'}</p>
                {fortyFiveMinutesOfDay.forty_five_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {fortyFiveMinutesOfDay.forty_five_minutes_of_day.rows.map((r) => (
                      <li key={r.forty_five_minute}>{r.forty_five_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void fiftyMinutesOfDayRetention(); }}>
              <button type="submit" disabled={fiftyMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {fiftyMinutesOfDayBusy ? 'Judging…' : 'By fifty-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily fifty-minutes create cold pressure (final bucket partial, 23:20-23:59). Counts only — deletes nothing.</span>
            </form>
            {fiftyMinutesOfDay?.fifty_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{fiftyMinutesOfDay.fifty_minutes_of_day.summary ?? 'Fifty-minutes-of-day judged.'}</p>
                {fiftyMinutesOfDay.fifty_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {fiftyMinutesOfDay.fifty_minutes_of_day.rows.map((r) => (
                      <li key={r.fifty_minute}>{r.fifty_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void fiftyFiveMinutesOfDayRetention(); }}>
              <button type="submit" disabled={fiftyFiveMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {fiftyFiveMinutesOfDayBusy ? 'Judging…' : 'By fifty-five-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily fifty-five-minutes create cold pressure (final bucket partial, 23:50-23:59). Counts only — deletes nothing.</span>
            </form>
            {fiftyFiveMinutesOfDay?.fifty_five_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{fiftyFiveMinutesOfDay.fifty_five_minutes_of_day.summary ?? 'Fifty-five-minutes-of-day judged.'}</p>
                {fiftyFiveMinutesOfDay.fifty_five_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {fiftyFiveMinutesOfDay.fifty_five_minutes_of_day.rows.map((r) => (
                      <li key={r.fifty_five_minute}>{r.fifty_five_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void sixtyFiveMinutesOfDayRetention(); }}>
              <button type="submit" disabled={sixtyFiveMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {sixtyFiveMinutesOfDayBusy ? 'Judging…' : 'By sixty-five-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily sixty-five-minutes create cold pressure (final bucket partial, 23:50-23:59). Counts only — deletes nothing.</span>
            </form>
            {sixtyFiveMinutesOfDay?.sixty_five_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{sixtyFiveMinutesOfDay.sixty_five_minutes_of_day.summary ?? 'Sixty-five-minutes-of-day judged.'}</p>
                {sixtyFiveMinutesOfDay.sixty_five_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {sixtyFiveMinutesOfDay.sixty_five_minutes_of_day.rows.map((r) => (
                      <li key={r.sixty_five_minute}>{r.sixty_five_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void seventyMinutesOfDayRetention(); }}>
              <button type="submit" disabled={seventyMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {seventyMinutesOfDayBusy ? 'Judging…' : 'By seventy-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily seventy-minutes create cold pressure (final bucket partial, 23:50-23:59). Counts only — deletes nothing.</span>
            </form>
            {seventyMinutesOfDay?.seventy_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{seventyMinutesOfDay.seventy_minutes_of_day.summary ?? 'Seventy-minutes-of-day judged.'}</p>
                {seventyMinutesOfDay.seventy_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {seventyMinutesOfDay.seventy_minutes_of_day.rows.map((r) => (
                      <li key={r.seventy_minute}>{r.seventy_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void seventyFiveMinutesOfDayRetention(); }}>
              <button type="submit" disabled={seventyFiveMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {seventyFiveMinutesOfDayBusy ? 'Judging…' : 'By seventy-five-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily seventy-five-minutes create cold pressure (final bucket partial, 23:45-23:59). Counts only — deletes nothing.</span>
            </form>
            {seventyFiveMinutesOfDay?.seventy_five_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{seventyFiveMinutesOfDay.seventy_five_minutes_of_day.summary ?? 'Seventy-five-minutes-of-day judged.'}</p>
                {seventyFiveMinutesOfDay.seventy_five_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {seventyFiveMinutesOfDay.seventy_five_minutes_of_day.rows.map((r) => (
                      <li key={r.seventy_five_minute}>{r.seventy_five_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void eightyMinutesOfDayRetention(); }}>
              <button type="submit" disabled={eightyMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {eightyMinutesOfDayBusy ? 'Judging…' : 'By eighty-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily eighty-minutes create cold pressure (80 divides 1440 exactly, 18 buckets). Counts only — deletes nothing.</span>
            </form>
            {eightyMinutesOfDay?.eighty_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{eightyMinutesOfDay.eighty_minutes_of_day.summary ?? 'Eighty-minutes-of-day judged.'}</p>
                {eightyMinutesOfDay.eighty_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {eightyMinutesOfDay.eighty_minutes_of_day.rows.map((r) => (
                      <li key={r.eighty_minute}>{r.eighty_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void eightyFiveMinutesOfDayRetention(); }}>
              <button type="submit" disabled={eightyFiveMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {eightyFiveMinutesOfDayBusy ? 'Judging…' : 'By eighty-five-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily eighty-five-minutes create cold pressure (85 does not divide 1440, final bucket partial 22:40-23:59). Counts only — deletes nothing.</span>
            </form>
            {eightyFiveMinutesOfDay?.eighty_five_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{eightyFiveMinutesOfDay.eighty_five_minutes_of_day.summary ?? 'Eighty-five-minutes-of-day judged.'}</p>
                {eightyFiveMinutesOfDay.eighty_five_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {eightyFiveMinutesOfDay.eighty_five_minutes_of_day.rows.map((r) => (
                      <li key={r.eighty_five_minute}>{r.eighty_five_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void ninetyMinutesOfDayRetention(); }}>
              <button type="submit" disabled={ninetyMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {ninetyMinutesOfDayBusy ? 'Judging…' : 'By ninety-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily ninety-minutes create cold pressure (90 divides 1440 exactly, 16 buckets). Counts only — deletes nothing.</span>
            </form>
            {ninetyMinutesOfDay?.ninety_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{ninetyMinutesOfDay.ninety_minutes_of_day.summary ?? 'Ninety-minutes-of-day judged.'}</p>
                {ninetyMinutesOfDay.ninety_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {ninetyMinutesOfDay.ninety_minutes_of_day.rows.map((r) => (
                      <li key={r.ninety_minute}>{r.ninety_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void ninetyFiveMinutesOfDayRetention(); }}>
              <button type="submit" disabled={ninetyFiveMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {ninetyFiveMinutesOfDayBusy ? 'Judging…' : 'By ninety-five-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily ninety-five-minutes create cold pressure (95 does not divide 1440, 16 buckets, final partial). Counts only — deletes nothing.</span>
            </form>
            {ninetyFiveMinutesOfDay?.ninety_five_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{ninetyFiveMinutesOfDay.ninety_five_minutes_of_day.summary ?? 'Ninety-five-minutes-of-day judged.'}</p>
                {ninetyFiveMinutesOfDay.ninety_five_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {ninetyFiveMinutesOfDay.ninety_five_minutes_of_day.rows.map((r) => (
                      <li key={r.ninety_five_minute}>{r.ninety_five_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            <form className="mt-4 flex flex-wrap items-center gap-3" onSubmit={(event) => { event.preventDefault(); void hundredMinutesOfDayRetention(); }}>
              <button type="submit" disabled={hundredMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {hundredMinutesOfDayBusy ? 'Judging…' : 'By hundred-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily hundred-minutes create cold pressure (100 does not divide 1440, 15 buckets, final partial 40m). Counts only — deletes nothing.</span>
            </form>
            {hundredMinutesOfDay?.hundred_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{hundredMinutesOfDay.hundred_minutes_of_day.summary ?? 'Hundred-minutes-of-day judged.'}</p>
                {hundredMinutesOfDay.hundred_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {hundredMinutesOfDay.hundred_minutes_of_day.rows.map((r) => (
                      <li key={r.hundred_minute}>{r.hundred_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
              <button type="submit" disabled={hundredFiveMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {hundredFiveMinutesOfDayBusy ? 'Judging…' : 'By hundred-five-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily hundred-five-minutes create cold pressure (105 does not divide 1440, 14 buckets, final partial 75m). Counts only — deletes nothing.</span>
            </form>
            {hundredFiveMinutesOfDay?.hundred_five_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{hundredFiveMinutesOfDay.hundred_five_minutes_of_day.summary ?? 'Hundred-five-minutes-of-day judged.'}</p>
                {hundredFiveMinutesOfDay.hundred_five_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {hundredFiveMinutesOfDay.hundred_five_minutes_of_day.rows.map((r) => (
                      <li key={r.hundred_five_minute}>{r.hundred_five_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
              <button type="submit" disabled={hundredTenMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {hundredTenMinutesOfDayBusy ? 'Judging…' : 'By hundred-ten-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily hundred-ten-minutes create cold pressure (110 does not divide 1440, 14 buckets, final partial 10m). Counts only — deletes nothing.</span>
            </form>
            {hundredTenMinutesOfDay?.hundred_ten_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{hundredTenMinutesOfDay.hundred_ten_minutes_of_day.summary ?? 'Hundred-ten-minutes-of-day judged.'}</p>
                {hundredTenMinutesOfDay.hundred_ten_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {hundredTenMinutesOfDay.hundred_ten_minutes_of_day.rows.map((r) => (
                      <li key={r.hundred_ten_minute}>{r.hundred_ten_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
              <button type="submit" disabled={hundredFifteenMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {hundredFifteenMinutesOfDayBusy ? 'Judging…' : 'By hundred-fifteen-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily hundred-fifteen-minutes create cold pressure (115 does not divide 1440, 13 buckets, final partial 60m). Counts only — deletes nothing.</span>
            </form>
            {hundredFifteenMinutesOfDay?.hundred_fifteen_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{hundredFifteenMinutesOfDay.hundred_fifteen_minutes_of_day.summary ?? 'Hundred-fifteen-minutes-of-day judged.'}</p>
                {hundredFifteenMinutesOfDay.hundred_fifteen_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {hundredFifteenMinutesOfDay.hundred_fifteen_minutes_of_day.rows.map((r) => (
                      <li key={r.hundred_fifteen_minute}>{r.hundred_fifteen_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
              <button type="submit" disabled={hundredTwentyMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {hundredTwentyMinutesOfDayBusy ? 'Judging…' : 'By hundred-twenty-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily hundred-twenty-minutes create cold pressure (120 divides 1440 exactly, 12 buckets). Counts only — deletes nothing.</span>
            </form>
            {hundredTwentyMinutesOfDay?.hundred_twenty_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{hundredTwentyMinutesOfDay.hundred_twenty_minutes_of_day.summary ?? 'Hundred-twenty-minutes-of-day judged.'}</p>
                {hundredTwentyMinutesOfDay.hundred_twenty_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {hundredTwentyMinutesOfDay.hundred_twenty_minutes_of_day.rows.map((r) => (
                      <li key={r.hundred_twenty_minute}>{r.hundred_twenty_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
            ) : null}
              <button type="submit" disabled={hundredTwentyFiveMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {hundredTwentyFiveMinutesOfDayBusy ? 'Judging…' : 'By hundred-twenty-five-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily hundred-twenty-five-minutes create cold pressure (120 does not divide 1440 exactly, 12 buckets). Counts only — deletes nothing.</span>
            </form>
            {hundredTwentyFiveMinutesOfDay?.hundred_twenty_five_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{hundredTwentyFiveMinutesOfDay.hundred_twenty_five_minutes_of_day.summary ?? 'Hundred-twenty-five-minutes-of-day judged.'}</p>
                {hundredTwentyFiveMinutesOfDay.hundred_twenty_five_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {hundredTwentyFiveMinutesOfDay.hundred_twenty_five_minutes_of_day.rows.map((r) => (
                      <li key={r.hundred_twenty_five_minute}>{r.hundred_twenty_five_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
              <button type="submit" disabled={hundredThirtyMinutesOfDayBusy} className="rounded-xl bg-[#7c5cff] px-4 py-2 text-sm font-medium text-white disabled:opacity-60">
                {hundredThirtyMinutesOfDayBusy ? 'Judging…' : 'By hundred-thirty-minute-of-day'}
              </button>
              <span className="text-sm text-[#9aa5c7]">Which UTC daily hundred-thirty-minutes create cold pressure (130 does not divide 1440, 12 buckets, final bucket partial 10m). Counts only — deletes nothing.</span>
            </form>
            {hundredThirtyMinutesOfDay?.hundred_thirty_minutes_of_day ? (
              <div className="mt-3 text-sm text-[#c6cdea]">
                <p>{hundredThirtyMinutesOfDay.hundred_thirty_minutes_of_day.summary ?? 'Hundred-thirty-minutes-of-day judged.'}</p>
                {hundredThirtyMinutesOfDay.hundred_thirty_minutes_of_day.rows?.length ? (
                  <ul className="mt-2 space-y-1 text-[#9aa5c7]">
                    {hundredThirtyMinutesOfDay.hundred_thirty_minutes_of_day.rows.map((r) => (
                      <li key={r.hundred_thirty_minute}>{r.hundred_thirty_minute} (UTC): {r.total} ({r.keep} keep, {r.archive} archive, {r.purge_candidates} purge-candidates, {r.protected} protected, {(r.cold_permille / 10).toFixed(1)}% cold)</li>
                    ))}
                  </ul>
                ) : null}
              </div>
            {retention.plan.reasons?.length ? (
              <ul className="mt-3 space-y-1 text-sm text-[#9aa5c7]">
                {retention.plan.reasons.filter((r) => r.count > 0).map((r) => (
                  <li key={r.reason}>{r.reason}: {r.count}</li>
                ))}
              </ul>
            ) : null}
            {retention.rooms?.length ? (
              <ul className="mt-3 space-y-2">
                {retention.rooms.map((r) => (
                  <li key={r.room} className="flex flex-wrap justify-between gap-2 rounded-xl border border-[#232b4a] px-4 py-3 text-sm">
                    <span>{r.room}</span>
                    <span className="text-[#9aa5c7]">{r.total ?? 0} total · {r.keep ?? 0} keep · {r.archive ?? 0} archive · {r.purge_candidates ?? 0} purge-candidates</span>
                  </li>
                ))}
              </ul>
            ) : null}
          </section>
        ) : null}

        {mega?.digest ? (
          <p className="mt-6 rounded-2xl border border-[#232b4a] bg-[#141a2e] p-5 text-sm text-[#c6cdea]">{mega.digest}</p>
        ) : null}

        {mega?.software?.room_rows?.length ? (
          <ul className="mt-6 space-y-2">
            {mega.software.room_rows.map((r) => (
              <li key={r.room} className="flex justify-between rounded-xl border border-[#232b4a] bg-[#141a2e] px-4 py-3 text-sm">
                <span>{r.room}</span><span className="text-[#9aa5c7]">{r.agents} agents · {r.tasks} tasks</span>
              </li>
            ))}
          </ul>
        ) : null}
      </div>
    </main>
  );
}
