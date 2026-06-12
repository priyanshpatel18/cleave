import {
  Card,
  CardContent,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";

/**
 * Mock open position record. Real values will come from per-account
 * positions PDA + an in-process Greeks reconstruction.
 */
type Position = {
  id: string;
  market: string;
  side: "long" | "short";
  contracts: number;
  avgPrice: number;
  mark: number;
  delta: number;
  gamma: number;
  vega: number;
  theta: number;
  unrealized: number;
};

const POSITIONS: Position[] = [
  {
    id: "p1",
    market: "C-200-26DEC25",
    side: "long",
    contracts: 5,
    avgPrice: 6.92,
    mark: 7.34,
    delta: 0.54,
    gamma: 0.012,
    vega: 0.41,
    theta: -0.09,
    unrealized: 2.1,
  },
  {
    id: "p2",
    market: "P-180-26DEC25",
    side: "short",
    contracts: 3,
    avgPrice: 2.08,
    mark: 1.94,
    delta: 0.18,
    gamma: 0.008,
    vega: -0.27,
    theta: 0.06,
    unrealized: 0.42,
  },
];

function fmtSigned(n: number, digits = 2) {
  const s = n.toFixed(digits);
  return n >= 0 ? `+${s}` : s;
}

export function PositionPanel() {
  const realized = 18.42;

  return (
    <Card className="flex h-full flex-col">
      <CardHeader className="flex flex-row items-center justify-between border-b">
        <CardTitle>Positions</CardTitle>
        <div className="flex items-center gap-3 text-[0.6875rem]">
          <div className="flex items-center gap-1.5">
            <span className="text-muted-foreground">Realized PnL</span>
            <span
              className={cn(
                "num font-semibold",
                realized >= 0
                  ? "text-[color:var(--bid)]"
                  : "text-[color:var(--ask)]"
              )}
            >
              {fmtSigned(realized)} USDC
            </span>
          </div>
        </div>
      </CardHeader>
      <CardContent className="flex-1 overflow-auto p-0">
        <Table className="num">
          <TableHeader className="sticky top-0 bg-card">
            <TableRow>
              <TableHead>Market</TableHead>
              <TableHead>Side</TableHead>
              <TableHead className="text-right">Size</TableHead>
              <TableHead className="text-right">Avg</TableHead>
              <TableHead className="text-right">Mark</TableHead>
              <TableHead className="text-right">Δ</TableHead>
              <TableHead className="text-right">Γ</TableHead>
              <TableHead className="text-right">Vega</TableHead>
              <TableHead className="text-right">Θ</TableHead>
              <TableHead className="text-right">Unrealized</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {POSITIONS.map((p) => (
              <TableRow key={p.id} className="hover:bg-accent/30">
                <TableCell className="font-medium">{p.market}</TableCell>
                <TableCell>
                  <Badge
                    variant="outline"
                    className={cn(
                      p.side === "long"
                        ? "border-[color:var(--bid)]/40 text-[color:var(--bid)]"
                        : "border-[color:var(--ask)]/40 text-[color:var(--ask)]"
                    )}
                  >
                    {p.side}
                  </Badge>
                </TableCell>
                <TableCell className="text-right">{p.contracts}</TableCell>
                <TableCell className="text-right">{p.avgPrice.toFixed(2)}</TableCell>
                <TableCell className="text-right">{p.mark.toFixed(2)}</TableCell>
                <TableCell className="text-right">{p.delta.toFixed(2)}</TableCell>
                <TableCell className="text-right text-muted-foreground">
                  {p.gamma.toFixed(3)}
                </TableCell>
                <TableCell className="text-right text-muted-foreground">
                  {p.vega.toFixed(2)}
                </TableCell>
                <TableCell className="text-right text-muted-foreground">
                  {p.theta.toFixed(2)}
                </TableCell>
                <TableCell
                  className={cn(
                    "text-right font-semibold",
                    p.unrealized >= 0
                      ? "text-[color:var(--bid)]"
                      : "text-[color:var(--ask)]"
                  )}
                >
                  {fmtSigned(p.unrealized)}
                </TableCell>
              </TableRow>
            ))}
            {POSITIONS.length === 0 ? (
              <TableRow>
                <TableCell
                  colSpan={10}
                  className="py-6 text-center text-muted-foreground"
                >
                  No open positions.
                </TableCell>
              </TableRow>
            ) : null}
          </TableBody>
        </Table>
      </CardContent>
    </Card>
  );
}
