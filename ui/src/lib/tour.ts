// First-scan tour: 5 steps, each pointing at a `data-tour` element. Plain 해요체, same wording as the tab intros in help.ts.
export interface TourStep { target: string; title: string; text: string; folderText: string }
export const STEPS: TourStep[] = [
  { target: "summary", title: "요약",
    text: "디스크가 얼마나 찼는지, 정리하면 되찾을 수 있는 공간이 얼마인지 한눈에 보여줘요. 숫자 옆 ?를 누르면 설명이 나와요.",
    folderText: "이 폴더의 스캔 크기와, 정리하면 되찾을 수 있는 공간을 보여줘요. 숫자 옆 ?를 누르면 설명이 나와요." },
  { target: "owners", title: "주인별",
    text: "폴더 대신, 그 공간을 만든 게임·프로그램 기준으로 묶어서 보여줘요. 무엇이 큰지 찾을 때 좋아요.",
    folderText: "폴더 대신, 그 공간을 만든 게임·프로그램 기준으로 묶어서 보여줘요. 무엇이 큰지 찾을 때 좋아요." },
  { target: "folders", title: "폴더별",
    text: "실제 폴더 구조 그대로 보여줘요. 폴더를 눌러 안으로 들어가 보세요.",
    folderText: "실제 폴더 구조 그대로 보여줘요. 폴더를 눌러 안으로 들어가 보세요." },
  { target: "suggest", title: "정리 제안",
    text: "지워도 되는 것과 그 이유를 모아 보여줘요. 지우기 전에는 항상 확인 창이 떠요.",
    folderText: "지워도 되는 것과 그 이유를 모아 보여줘요. 지우기 전에는 항상 확인 창이 떠요." },
  { target: "backups", title: "설정 백업",
    text: "게임·프로그램을 제거하기 전에 만든 설정 백업이에요. 다시 설치한 뒤 여기서 되돌릴 수 있어요.",
    folderText: "게임·프로그램을 제거하기 전에 만든 설정 백업이에요. 다시 설치한 뒤 여기서 되돌릴 수 있어요." },
];
