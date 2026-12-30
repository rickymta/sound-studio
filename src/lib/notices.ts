import type { Api, Notice } from './types';

interface NoticeInfo {
  tone: 'danger' | 'warn' | 'info';
  text: string;
  action?: { label: string; run(api: Api): Promise<unknown> };
}

/** Most serious first; this is also the order on screen. */
export const NOTICES: Record<Notice, NoticeInfo> = {
  outputLost: {
    tone: 'danger',
    text: 'Loa đang dùng đã bị rút nên tiếng đã tắt. Cắm lại hoặc chọn loa khác, rồi bấm Bật tiếng.',
  },
  musicLost: {
    tone: 'danger',
    text: 'Đường nhạc (thiết bị SoundStudio) vừa ngắt nên tiếng đã tắt. Hãy kiểm tra nó trong cài đặt âm thanh, rồi bấm Bật tiếng.',
    action: { label: 'Mở cài đặt âm thanh', run: (api) => api.openLink('sound-settings') },
  },
  guardLost: {
    tone: 'danger',
    text: 'Tiếng đã tắt vì phần giúp trả lại loa khi có sự cố không chạy được. Hãy bấm Bật tiếng; nếu vẫn bị, cài lại SoundStudio.',
  },
  listenFailed: {
    tone: 'danger',
    text: 'Chưa tự bật được Nghe nhạc. Hãy bấm Bật tiếng để thử lại và xem lý do.',
  },
  micLost: {
    tone: 'danger',
    text: 'Micro đã bị rút. Nhạc vẫn chạy; cắm lại micro rồi bật giọng.',
    action: { label: 'Bật lại giọng', run: (api) => api.enableVoice() },
  },
  howlDucked: {
    tone: 'danger',
    text: 'Loa bị hú nên giọng vừa được hạ nhỏ. Hãy đưa micro ra xa và không hướng vào loa.',
  },
  defaultTaken: {
    tone: 'warn',
    text: 'Một app khác đã giành lại loa của Windows nên nhạc có thể không đi qua đây.',
    action: { label: 'Chuyển lại', run: (api) => api.reclaimDefault() },
  },
  policyFailed: {
    tone: 'warn',
    text: 'Chưa tự chuyển được loa của Windows. Hãy chọn SoundStudio làm loa mặc định; hát xong nhớ chọn lại loa cũ.',
    action: { label: 'Mở cài đặt âm thanh', run: (api) => api.openLink('sound-settings') },
  },
  cableMissing: {
    tone: 'warn',
    text: 'Máy chưa có VB-CABLE, phần mềm của VB-Audio (www.vb-cable.com) giúp đưa nhạc vào đây. Bấm Cài VB-CABLE, chọn Yes khi Windows hỏi quyền, rồi khởi động lại máy. VB-CABLE là donationware: dùng miễn phí, thấy hữu ích thì ủng hộ tác giả. Cài VB-CABLE nghĩa là bạn đồng ý với giấy phép của VB-Audio, xem vb-cable\\readme.txt trong thư mục của SoundStudio.',
    action: { label: 'Cài VB-CABLE', run: (api) => api.installCable() },
  },
  cableInstalling: {
    tone: 'info',
    text: 'Đang cài VB-CABLE. Hãy chọn Yes khi Windows hỏi quyền, rồi đợi một chút.',
  },
  cableOff: {
    tone: 'warn',
    text: 'VB-CABLE đã được cài nhưng đang bị tắt. Mở cài đặt âm thanh của Windows, vào Tất cả thiết bị âm thanh, rồi cho phép lại cả hai đầu SoundStudio hoặc CABLE.',
    action: { label: 'Mở cài đặt âm thanh', run: (api) => api.openLink('sound-settings') },
  },
  cableRestart: {
    tone: 'warn',
    text: 'Đã cài xong VB-CABLE. Hãy khởi động lại máy trước khi dùng.',
  },
  diskFull: {
    tone: 'warn',
    text: 'Ổ đĩa đã đầy nên việc thu âm dừng lại. Phần đã thu vẫn được giữ.',
  },
  recordError: {
    tone: 'warn',
    text: 'Không ghi được file nên việc thu âm dừng lại. Phần đã thu vẫn được giữ.',
  },
  tooQuiet: {
    tone: 'warn',
    text: 'Tiếng ra đang quá nhỏ nên khó nghe thấy giọng. Hãy kéo Tổng lên, hoặc bấm phím tăng âm lượng.',
  },
  noMusic: {
    tone: 'info',
    text: 'Chưa nghe thấy nhạc. Hãy mở một bài; nếu vẫn im, app phát nhạc có thể đang chọn riêng một loa khác.',
  },
  deckstudioMic: {
    tone: 'warn',
    text: 'DeckStudio đang đưa tiếng micro điện thoại lẫn vào nhạc. Hãy bật Xuyên âm và chọn Điện thoại, hoặc tắt micro điện thoại trong DeckStudio.',
  },
  fxsoundRunning: {
    tone: 'info',
    text: 'FxSound đang chạy và có thể giành lại loa. Hãy thoát FxSound; khung Nhạc đã có các hiệu ứng tương tự.',
  },
  sharedFallback: {
    tone: 'info',
    text: 'Micro hoặc loa đang dùng chung với app khác nên giọng trễ hơn bình thường. Hãy đóng các app đó, tắt “Luôn dùng chung loa”, rồi bật lại tiếng.',
  },
  cableUnneeded: {
    tone: 'info',
    text: 'SoundStudio đã có loa riêng nên không cần VB-CABLE nữa. Gỡ VB-CABLE để app gọi không chọn nhầm CABLE Output làm micro.',
  },
  bluetooth: {
    tone: 'info',
    text: 'Thiết bị Bluetooth làm giọng về tai chậm, khó hát đúng nhịp. Nên dùng loa hoặc tai nghe có dây.',
  },
};

const ORDER = Object.keys(NOTICES) as Notice[];

export function bySeriousness(notices: Notice[]): Notice[] {
  return ORDER.filter((n) => notices.includes(n));
}
