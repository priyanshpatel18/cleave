import { Header } from "@/components/header";
import AdminDashboard from "@/app/admin/AdminDashboard";
import AdminGate from "@/app/admin/AdminGate";

export const metadata = {
  title: "Admin · CLEAVE",
};

export default function AdminPage() {
  return (
    <div className="flex h-[100dvh] flex-col overflow-hidden">
      <Header />
      <AdminGate>
        <AdminDashboard />
      </AdminGate>
    </div>
  );
}
