// Copy for the "?" help boxes and the one-line tab intros. Plain 해요체; title + 2-3 sentences each.
export interface HelpItem { term: string; title: string; text: string }
const h = (term: string, text: string, title = term): HelpItem => ({ term, title, text });

/** 원인 불명 with this scan's facts: how many folders could not be read, $MFT, and the admin hint only when not elevated. */
export function unexplainedHelp(o: { skipped: number; elevated: boolean; mft: boolean }): HelpItem {
  const unread = o.skipped > 0 ? `읽지 못한 폴더 ${o.skipped.toLocaleString("ko-KR")}개의 내용` : "읽지 못한 폴더의 내용";
  return h("원인 불명",
    `사용 중인 공간에서, 스캔으로 설명한 양을 뺀 나머지예요. Windows 저장소 예약(보통 수 GB), 복원 지점, 권한 등으로 ${unread}${o.mft ? ", NTFS 내부 파일" : ""}이 여기에 들어갈 수 있어요.` +
    (o.elevated ? "" : " 관리자로 다시 스캔하면 줄어들 수 있어요."));
}

export const HELP = {
  unexplained: unexplainedHelp({ skipped: 0, elevated: false, mft: false }),
  unclassified: h("분류 안 됨",
    "스캔은 했지만 어느 프로그램의 것인지 알 수 없는 용량이에요. 폴더별 탭에서 직접 열어 확인할 수 있어요. 주인별 탭 맨 아래에 큰 것부터 모아 보여줘요."),
  unlinked: h("연결되지 않은 앱 데이터",
    "설치된 프로그램 목록이나 게임 런처에서 주인을 찾지 못한 폴더예요. 이미 지운 프로그램이 남긴 데이터일 수 있어요. 필요한지는 직접 판단해 주세요."),
  unscannable: h("스캔 불가",
    "권한이 없어 확인하지 못한 영역이에요. 시스템 복원 지점 같은 것이 들어 있을 수 있어요."),
  reclaimable: h("되찾을 수 있는 공간",
    "바로 지워도 되는 것, 이 앱이 지울 수 있는 개발 캐시(최근 쓴 것 포함), 끄거나 비우면 전부 돌아오는 Windows 항목을 더한 값이에요. 이 앱이 지울 수 없는 항목, 줄일 양을 모르는 항목, 추천하지 않기 한 항목, 이미 정리한 항목은 빼요. 오래 안 쓴 게임·프로그램은 직접 판단할 일이라 넣지 않았어요. 그래서 묶음 크기를 더한 것보다 작을 수 있어요."),
  removable: h("바로 지워도 되는 것",
    "캐시, 임시 파일, 로그처럼 지워도 프로그램이 다시 만드는 것이에요. 정리하기 전에는 항상 확인 창이 떠요."),
  rebuildable: h("다시 만들 수 있는 것",
    "개발 도구가 다시 받거나 빌드하면 생기는 것이에요. 최근 30일 안에 쓴 것은 항목에 표시해요. 이 앱이 지울 수 없는 것은 되찾을 수 있음에 넣지 않아요."),
  setting: h("Windows 설정으로 줄이기",
    "파일을 지우는 게 아니라 Windows 설정을 바꿔서 줄이는 항목이에요. 끄거나 비우면 전부 돌아오는 것만 되찾을 수 있음에 넣고, 줄일 양을 모르는 것은 빼요."),
  stale: h("오래 안 쓴 게임·프로그램",
    "오래 쓰지 않은 게임·프로그램이에요. 지울지는 직접 판단해 주세요. 크기는 되찾을 수 있음에 넣지 않아요."),
  notice: h("크기 알림",
    "디스크를 많이 차지하지만 최근에 쓴 게임·프로그램이에요. 추천이 아니라 알림이에요. [알림 끄기]로 숨길 수 있어요."),
  unknown: h("사용 기록 확인 불가",
    "마지막 사용을 알 수 없어요. 필요한지 직접 판단해 주세요. 크기는 되찾을 수 있음에 넣지 않아요."),
  other: h("그 밖의 게임·프로그램",
    "정리 제안 기준에 해당하지 않는 게임·프로그램이에요. 추천하지 않기나 알림 끄기 한 것도 여기에 모여요. 제거는 여기서도 할 수 있어요."),
  backups: h("설정 백업",
    "프로그램을 제거할 때 고른 폴더(설정·저장 데이터 등)를 복사해 둔 것이에요. 이 탭에서 확인하고, 프로그램을 다시 설치한 뒤 스캔하면 복원할 수 있어요. 관리자 모드에서는 복원할 수 없고, 복원하기 전에는 확인 창이 떠요."),
  devcache: h("개발 캐시",
    "개발 도구가 내려받거나 만들어 둔 파일이에요. 지워도 다시 받거나 빌드하면 생겨요. 지울 수 있는 것은 정리 제안 탭에서 볼 수 있어요."),
  usageSources: h("사용 기록 출처",
    "게임·프로그램을 마지막으로 쓴 때를 Steam 기록, Windows 게임 바, 시작 메뉴 실행 기록에서 찾아요. 읽기만 하고 아무것도 바꾸지 않아요."),
} satisfies Record<string, HelpItem>;

export type TabKey = "owners" | "folders" | "suggest" | "backups";
export const TABS: { key: TabKey; label: string }[] = [
  { key: "owners", label: "주인별" }, { key: "folders", label: "폴더별" }, { key: "suggest", label: "정리 제안" }, { key: "backups", label: "설정 백업" },
];
export const TAB_INTRO: Record<TabKey, string> = {
  owners: "폴더 대신, 그 공간을 만든 프로그램 기준으로 묶어서 보여줘요.",
  folders: "실제 폴더 구조 그대로 보여줘요. 폴더를 눌러 안으로 들어가 보세요.",
  suggest: "지워도 되는 것과 그 이유를 보여줘요. 삭제는 확인 창을 거쳐요.",
  backups: "제거하기 전에 만든 설정 백업이에요. 다시 설치한 뒤 여기서 되돌릴 수 있어요.",
};
