import { CircleHelp } from 'lucide-react';
import { Button } from './controls';

const TIPS = [
  ['Loa bị hú', 'Để micro xa loa, không hướng micro vào loa, rồi giảm Âm lượng giọng hoặc Tổng.'],
  ['Cần im ngay', 'Bấm phím tắt tiếng trên bàn phím: cả giọng lẫn nhạc đều im.'],
  [
    'Đang gọi Zoom hay app tương tự',
    'Nếu app đó dùng CABLE Output làm micro, người bên kia sẽ nghe thấy nhạc.',
  ],
  ['Đổi tông', 'Nhạc trễ thêm một chút, nên hình trên YouTube có thể đi trước tiếng.'],
  ['Kéo quá tay', 'Nhấp đúp vào thanh để về mức ban đầu. Phím mũi tên chỉnh từng chút một.'],
] as const;

export function Help() {
  return (
    <>
      <Button tone="quiet" popoverTarget="tips">
        <CircleHelp size={16} aria-hidden />
        Mẹo
      </Button>
      <div
        id="tips"
        popover="auto"
        role="dialog"
        aria-label="Mẹo khi hát"
        className="top-14 right-4 w-88 rounded-lg border border-line bg-raised p-4 text-ink shadow-2xl"
      >
        <h2 className="mb-2 font-desk text-base font-semibold">Mẹo khi hát</h2>
        <dl className="grid gap-2.5">
          {TIPS.map(([title, text]) => (
            <div key={title}>
              <dt className="font-semibold">{title}</dt>
              <dd className="text-muted">{text}</dd>
            </div>
          ))}
        </dl>
      </div>
    </>
  );
}
